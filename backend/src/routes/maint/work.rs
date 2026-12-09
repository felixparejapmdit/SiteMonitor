//! Phase 3: maintenance work orders and individual accountability.
//!
//! Assignment is not participation: only logged contributions (SM-F05) count
//! as work done, and a work order can't be completed without one (after a
//! failed verification or a reopen, without a new one). Closing needs an
//! independent verifier (SM-F06) who neither did nor led the work, recorded by
//! someone other than the person who completed it. Failed work goes back;
//! reopening keeps the history; cancelling needs a reason and an approver.
//! A work order covers concerns in one zone; linked concerns follow its status.

use std::collections::{BTreeSet, HashSet};

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, Utc};
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::Deserialize;
use serde_json::{json, Value};
use shared::maintenance::*;
use shared::Permission;
use uuid::Uuid;

use super::alerts::local_start;
use super::concerns::{concern_for, event as concern_event};
use super::foundation::READERS;
use super::{exists, insert, need, need_any, next_seq, notify, row, rows, st, text_of, update, update_where, Scope};
use crate::error::{AppError, AppResult};
use crate::state::{AppState, CurrentUser};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/maintenance/work-orders", get(list).post(create))
        .route("/maintenance/work-orders/{id}", get(detail))
        .route("/maintenance/work-orders/{id}/status", post(move_status))
        .route("/maintenance/work-orders/{id}/assignees", post(add_assignees))
        .route("/maintenance/work-orders/{id}/logs", post(add_log))
        .route("/maintenance/work-orders/{id}/materials", post(add_material))
        .route("/maintenance/work-orders/{id}/complete", post(complete))
        .route("/maintenance/work-orders/{id}/verify", post(verify))
        .route("/maintenance/work-orders/{id}/reopen", post(reopen))
        .route("/maintenance/work-orders/{id}/cancel", post(cancel))
        .route("/maintenance/work-logs", get(work_logs))
}

async fn order_for(db: &impl ConnectionTrait, scope: &Scope, id: Uuid, lock: bool) -> AppResult<WorkOrder> {
    let sql = if lock { "SELECT to_jsonb(x) AS j FROM maint_work_orders x WHERE id = $1 FOR UPDATE" } else { "SELECT to_jsonb(x) AS j FROM maint_work_orders x WHERE id = $1" };
    row::<WorkOrder>(db, sql, vec![id.into()]).await?.filter(|w| scope.sees(w.area_id)).ok_or_else(|| AppError::not_found("work order"))
}

async fn ids(db: &impl ConnectionTrait, sql: &str, id: Uuid, col: &str) -> AppResult<Vec<Uuid>> {
    Ok(db.query_all(st(sql, vec![id.into()])).await?.into_iter().filter_map(|r| r.try_get::<Uuid>("", col).ok()).collect())
}

async fn to_row(db: &impl ConnectionTrait, scope: &Scope, o: WorkOrder) -> AppResult<WorkOrderRow> {
    let issue_ids = ids(db, "SELECT issue_id FROM maint_work_order_issues WHERE work_order_id = $1 ORDER BY issue_id", o.id, "issue_id").await?;
    let assignees = ids(db, "SELECT worker_id FROM maint_work_assignees WHERE work_order_id = $1 ORDER BY worker_id", o.id, "worker_id").await?;
    let contributors = ids(db, "SELECT DISTINCT worker_id FROM maint_work_logs WHERE work_order_id = $1 ORDER BY worker_id", o.id, "worker_id").await?;
    Ok(WorkOrderRow { area_label: scope.label(o.area_id), order: o, issue_ids, assignees, contributors })
}

/// `to_row` for a whole list in one query: each order with its concerns,
/// assignees and contributors, in the same (id) order.
#[derive(Deserialize)]
struct Linked {
    order: WorkOrder,
    issue_ids: Vec<Uuid>,
    assignees: Vec<Uuid>,
    contributors: Vec<Uuid>,
}

async fn work_event(db: &impl ConnectionTrait, wo: Uuid, kind: &str, detail: Value, reason: &str, actor: Uuid) -> AppResult<()> {
    let e = WorkEvent { id: Uuid::new_v4(), work_order_id: wo, kind: kind.into(), detail, reason: reason.trim().into(), actor: Some(actor), at: Utc::now() };
    insert(db, "maint_work_events", &e).await
}

/// Each linked concern takes its status from all of its work orders. The
/// concern row is locked first, so two orders finishing at once can't both
/// read a stale picture. The order's own zone check has already passed, so
/// the concerns are read without the acting person's zone filter. Reopening
/// work brings a concern that this work closed back to life. Locks are taken
/// in id order, so two orders sharing concerns can't deadlock.
async fn sync_concerns(db: &impl ConnectionTrait, wo: Uuid, actor: Uuid, reopening: bool) -> AppResult<()> {
    for issue in ids(db, "SELECT issue_id FROM maint_work_order_issues WHERE work_order_id = $1 ORDER BY issue_id", wo, "issue_id").await? {
        let d: ConcernDetail = row(db, "SELECT to_jsonb(c) AS j FROM maint_concern_details c WHERE issue_id = $1 FOR UPDATE", vec![issue.into()])
            .await?
            .ok_or_else(|| AppError::not_found("concern"))?;
        let statuses: Vec<WorkStatus> = rows::<WorkOrder>(
            db,
            "SELECT to_jsonb(w) AS j FROM maint_work_orders w JOIN maint_work_order_issues l ON l.work_order_id = w.id WHERE l.issue_id = $1",
            vec![issue.into()],
        )
        .await?
        .into_iter()
        .map(|w| w.status)
        .collect();
        let current = if reopening && d.status == ConcernStatus::Closed && d.disposition.is_empty() { ConcernStatus::InProgress } else { d.status };
        let has_owner = d.owner_worker_id.is_some() || !d.owner_department.trim().is_empty();
        let next = concern_status_from(&statuses, current, has_owner);
        if next != d.status {
            let mut nd = d.clone();
            let expect = nd.version;
            nd.status = next;
            nd.closed_at = if next == ConcernStatus::Closed { Some(Utc::now()) } else { None };
            nd.version += 1;
            update_where(db, "maint_concern_details", "issue_id", issue, &nd, expect).await?;
            concern_event(db, issue, "status", json!({ "from": d.status, "to": next, "work_order_id": wo }), "", actor).await?;
        }
    }
    Ok(())
}

#[derive(Deserialize, Default)]
struct ListQuery {
    status: Option<WorkStatus>,
    /// Only orders that aren't closed or cancelled (the page's "Open").
    #[serde(default)]
    open: bool,
    worker: Option<Uuid>,
    area: Option<Uuid>,
    issue: Option<Uuid>,
    asset: Option<Uuid>,
    project: Option<Uuid>,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
}

/// Work orders, filtered by status, person (assigned, lead or contributed),
/// area, concern, equipment, linked project and the dates they were raised.
/// Every filter and the person's zones apply in SQL before the cap, so
/// history is found; each order's links come in the same query.
async fn list(State(state): State<AppState>, user: CurrentUser, Query(q): Query<ListQuery>) -> AppResult<Json<Vec<WorkOrderRow>>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    Ok(Json(list_rows(&state.db, &scope, &q, 2000).await?))
}

async fn list_rows(db: &impl ConnectionTrait, scope: &Scope, q: &ListQuery, cap: i64) -> AppResult<Vec<WorkOrderRow>> {
    let within: sea_orm::Value = q.area.map(|a| json!(scope.subtree(a))).into();
    let found: Vec<Linked> = rows(
        db,
        "SELECT jsonb_build_object('order', to_jsonb(x), \
           'issue_ids', COALESCE((SELECT jsonb_agg(i.issue_id ORDER BY i.issue_id) FROM maint_work_order_issues i WHERE i.work_order_id = x.id), '[]'::jsonb), \
           'assignees', COALESCE((SELECT jsonb_agg(a.worker_id ORDER BY a.worker_id) FROM maint_work_assignees a WHERE a.work_order_id = x.id), '[]'::jsonb), \
           'contributors', COALESCE((SELECT jsonb_agg(DISTINCT l.worker_id ORDER BY l.worker_id) FROM maint_work_logs l WHERE l.work_order_id = x.id), '[]'::jsonb)) AS j \
         FROM maint_work_orders x \
         WHERE ($1::uuid IS NULL OR x.asset_id = $1) AND ($2::uuid IS NULL OR x.work_item_id = $2) \
         AND ($3::timestamptz IS NULL OR x.created_at >= $3) AND ($4::timestamptz IS NULL OR x.created_at < $4) \
         AND ($5::jsonb IS NULL OR x.area_id IN (SELECT jsonb_array_elements_text($5::jsonb)::uuid)) \
         AND ($6::jsonb IS NULL OR x.area_id IN (SELECT jsonb_array_elements_text($6::jsonb)::uuid)) \
         AND ($7::text IS NULL OR x.status = $7) AND (NOT $8 OR x.status NOT IN ('Closed', 'Cancelled')) \
         AND ($9::uuid IS NULL OR x.lead_worker_id = $9 \
              OR EXISTS (SELECT 1 FROM maint_work_assignees a WHERE a.work_order_id = x.id AND a.worker_id = $9) \
              OR EXISTS (SELECT 1 FROM maint_work_logs l WHERE l.work_order_id = x.id AND l.worker_id = $9)) \
         AND ($10::uuid IS NULL OR EXISTS (SELECT 1 FROM maint_work_order_issues i WHERE i.work_order_id = x.id AND i.issue_id = $10)) \
         ORDER BY x.created_at DESC, x.id DESC LIMIT $11",
        vec![
            q.asset.into(),
            q.project.into(),
            q.from.map(local_start).into(),
            q.to.and_then(|t| t.succ_opt()).map(local_start).into(),
            scope.sql(),
            within,
            text_of(q.status),
            q.open.into(),
            q.worker.into(),
            q.issue.into(),
            cap.into(),
        ],
    )
    .await?;
    Ok(found
        .into_iter()
        .map(|l| WorkOrderRow { area_label: scope.label(l.order.area_id), order: l.order, issue_ids: l.issue_ids, assignees: l.assignees, contributors: l.contributors })
        .collect())
}

async fn full(db: &impl ConnectionTrait, scope: &Scope, o: WorkOrder) -> AppResult<WorkOrderFull> {
    let row = to_row(db, scope, o).await?;
    let mut concerns = vec![];
    for i in &row.issue_ids {
        if let Ok(c) = concern_for(db, scope, *i).await {
            concerns.push(c);
        }
    }
    let id = row.order.id;
    Ok(WorkOrderFull {
        logs: rows(db, "SELECT to_jsonb(x) AS j FROM maint_work_logs x WHERE work_order_id = $1 ORDER BY started_at", vec![id.into()]).await?,
        materials: rows(db, "SELECT to_jsonb(x) AS j FROM maint_work_materials x WHERE work_order_id = $1 ORDER BY recorded_at", vec![id.into()]).await?,
        verifications: rows(db, "SELECT to_jsonb(x) AS j FROM maint_verifications x WHERE work_order_id = $1 ORDER BY recorded_at", vec![id.into()]).await?,
        events: rows(db, "SELECT to_jsonb(x) AS j FROM maint_work_events x WHERE work_order_id = $1 ORDER BY at", vec![id.into()]).await?,
        concerns,
        row,
    })
}

async fn detail(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<WorkOrderFull>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let o = order_for(&state.db, &scope, id, false).await?;
    Ok(Json(full(&state.db, &scope, o).await?))
}

async fn check_workers(db: &impl ConnectionTrait, list: &[Uuid]) -> AppResult<()> {
    for w in list {
        if !exists(db, "workers", *w).await? {
            return Err(AppError::bad("Pick people from Personnel."));
        }
    }
    Ok(())
}

/// A work order for one or more open concerns in the same zone.
async fn create(State(state): State<AppState>, user: CurrentUser, Json(req): Json<NewWorkOrder>) -> AppResult<Json<WorkOrderFull>> {
    need(&user, Permission::AssignWork)?;
    let scope = Scope::load(&state.db, &user).await?;
    if req.issue_ids.is_empty() {
        return Err(AppError::bad("A work order is for at least one concern."));
    }
    let title = req.title.trim();
    if title.is_empty() || title.chars().count() > 200 {
        return Err(AppError::bad("Give the work order a short title (up to 200 characters)."));
    }
    let mut people: Vec<Uuid> = req.assignees.clone();
    people.extend(req.lead_worker_id);
    check_workers(&state.db, &people).await?;
    if let Some(w) = req.work_item_id {
        user.require_job(&state.db, w).await?;
    }
    if let Some(a) = req.asset_id {
        if !exists(&state.db, "assets", a).await? {
            return Err(AppError::bad("That equipment doesn't exist."));
        }
    }
    let txn = state.db.begin().await?;
    // Locked before the checks, in id order like sync_concerns, so a concern closed at the same time is seen.
    for i in req.issue_ids.iter().collect::<BTreeSet<_>>() {
        txn.execute(st("SELECT 1 FROM maint_concern_details WHERE issue_id = $1 FOR UPDATE", vec![(*i).into()])).await?;
    }
    let mut seen = HashSet::new();
    let mut concerns = vec![];
    for i in req.issue_ids.iter().filter(|i| seen.insert(**i)) {
        let c = concern_for(&txn, &scope, *i).await?;
        if !c.detail.status.is_active() {
            return Err(AppError::bad(format!("\u{201c}{}\u{201d} is closed.", c.title)));
        }
        concerns.push(c);
    }
    let area = concerns[0].area_id;
    if concerns.iter().any(|c| c.area_id != area) {
        return Err(AppError::bad("A work order covers concerns in one zone. Make one work order per zone."));
    }
    scope.writable(area)?;
    let priority = req.priority.unwrap_or_else(|| concerns.iter().map(|c| c.detail.priority).min().unwrap_or(Priority::P3));
    let year = Local::now().year();
    let seq = next_seq(&txn, "maint_serials", &format!("WO-{year}")).await?;
    let now = Utc::now();
    let o = WorkOrder {
        id: Uuid::new_v4(),
        wo_number: form_serial("WO", year, seq),
        title: title.into(),
        scope: req.scope.trim().into(),
        priority,
        status: if req.lead_worker_id.is_some() { WorkStatus::Assigned } else { WorkStatus::AwaitingAssessment },
        status_reason: String::new(),
        area_id: area,
        asset_id: req.asset_id.or(concerns.iter().find_map(|c| c.detail.asset_id)),
        work_item_id: req.work_item_id,
        lead_worker_id: req.lead_worker_id,
        supervisor_name: req.supervisor_name.trim().into(),
        contractor: req.contractor.trim().into(),
        safety_notes: req.safety_notes.trim().into(),
        materials_estimate: req.materials_estimate.trim().into(),
        target_date: req.target_date,
        warranty_until: None,
        created_by: Some(user.0.id),
        created_at: now,
        completed_at: None,
        completed_by: None,
        closed_at: None,
        cancel_reason: String::new(),
        cancel_approved_by: None,
        reopen_count: 0,
        completion_results: String::new(),
        version: 0,
    };
    insert(&txn, "maint_work_orders", &o).await?;
    for c in &concerns {
        txn.execute(st("INSERT INTO maint_work_order_issues (work_order_id, issue_id) VALUES ($1, $2)", vec![o.id.into(), c.id.into()])).await?;
        concern_event(&txn, c.id, "work-order", json!({ "work_order_id": o.id, "wo_number": o.wo_number }), "", user.0.id).await?;
    }
    for w in people.iter().collect::<HashSet<_>>() {
        txn.execute(st("INSERT INTO maint_work_assignees (work_order_id, worker_id) VALUES ($1, $2)", vec![o.id.into(), (*w).into()])).await?;
    }
    work_event(&txn, o.id, "created", json!({ "issues": req.issue_ids, "assignees": people }), "", user.0.id).await?;
    sync_concerns(&txn, o.id, user.0.id, false).await?;
    let out = full(&txn, &scope, o).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct MoveRequest {
    to: WorkStatus,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    lead_worker_id: Option<Uuid>,
    #[serde(default)]
    version: i32,
}

/// Moves between working stages. Waiting and mitigation need the reason;
/// assigning needs a lead.
async fn move_status(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<MoveRequest>) -> AppResult<Json<WorkOrderFull>> {
    need(&user, Permission::AssignWork)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let mut o = order_for(&txn, &scope, id, true).await?;
    if o.version != req.version {
        return Err(AppError::Conflict("This work order was changed by someone else. Reload it and try again.".into()));
    }
    if !o.status.can_move(req.to) {
        return Err(AppError::bad(format!("A work order can't go from \u{201c}{}\u{201d} to \u{201c}{}\u{201d}.", o.status.label(), req.to.label())));
    }
    let reason = req.reason.trim();
    if (req.to.is_waiting() || req.to == WorkStatus::Mitigated) && reason.is_empty() {
        return Err(AppError::bad("Say what it is waiting for (or what was done to make it safe)."));
    }
    if req.to == WorkStatus::Assigned {
        let lead = req.lead_worker_id.or(o.lead_worker_id).ok_or_else(|| AppError::bad("Pick the lead from Personnel."))?;
        check_workers(&txn, &[lead]).await?;
        o.lead_worker_id = Some(lead);
        txn.execute(st("INSERT INTO maint_work_assignees (work_order_id, worker_id) VALUES ($1, $2) ON CONFLICT DO NOTHING", vec![o.id.into(), lead.into()])).await?;
    }
    let from = o.status;
    o.status = req.to;
    o.status_reason = reason.into();
    o.version += 1;
    update(&txn, "maint_work_orders", &o, Some(req.version)).await?;
    work_event(&txn, o.id, "status", json!({ "from": from, "to": req.to }), reason, user.0.id).await?;
    sync_concerns(&txn, o.id, user.0.id, false).await?;
    let out = full(&txn, &scope, o).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct AssigneesRequest {
    add: Vec<Uuid>,
}

/// Adds people to the assigned crew of an open work order (assignment only;
/// what each actually did is recorded with the contributions).
async fn add_assignees(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<AssigneesRequest>) -> AppResult<Json<WorkOrderFull>> {
    need(&user, Permission::AssignWork)?;
    let scope = Scope::load(&state.db, &user).await?;
    if req.add.is_empty() || req.add.len() > 200 {
        return Err(AppError::bad("Pick the people to add."));
    }
    check_workers(&state.db, &req.add).await?;
    let txn = state.db.begin().await?;
    let o = order_for(&txn, &scope, id, true).await?;
    if !o.status.is_open() {
        return Err(AppError::bad("This work order is closed."));
    }
    let mut added = vec![];
    for w in req.add.iter().collect::<HashSet<_>>() {
        let n = txn
            .execute(st("INSERT INTO maint_work_assignees (work_order_id, worker_id) VALUES ($1, $2) ON CONFLICT DO NOTHING", vec![o.id.into(), (*w).into()]))
            .await?
            .rows_affected();
        if n > 0 {
            added.push(*w);
        }
    }
    if !added.is_empty() {
        work_event(&txn, o.id, "crew-added", json!({ "assignees": added }), "", user.0.id).await?;
    }
    let out = full(&txn, &scope, o).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct LogRequest {
    worker_id: Uuid,
    task: String,
    started_at: DateTime<Utc>,
    ended_at: DateTime<Utc>,
    #[serde(default)]
    notes: String,
}

/// One person's actual contribution, as written on SM-F05.
async fn add_log(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<LogRequest>) -> AppResult<Json<WorkOrderFull>> {
    need(&user, Permission::LogWork)?;
    let scope = Scope::load(&state.db, &user).await?;
    if req.task.trim().is_empty() {
        return Err(AppError::bad("Write what this person did."));
    }
    if req.ended_at < req.started_at {
        return Err(AppError::bad("The work can't end before it starts."));
    }
    if req.ended_at > Utc::now() + Duration::minutes(5) {
        return Err(AppError::bad("Work times can't be in the future."));
    }
    check_workers(&state.db, &[req.worker_id]).await?;
    let txn = state.db.begin().await?;
    let o = order_for(&txn, &scope, id, true).await?;
    if !o.status.is_open() || o.status == WorkStatus::AwaitingAssessment {
        return Err(AppError::bad("Work can be recorded on an assigned, open work order only."));
    }
    let log = WorkLog {
        id: Uuid::new_v4(),
        work_order_id: o.id,
        worker_id: req.worker_id,
        task: req.task.trim().into(),
        started_at: req.started_at,
        ended_at: req.ended_at,
        notes: req.notes.trim().into(),
        recorded_by: Some(user.0.id),
        recorded_at: Utc::now(),
    };
    insert(&txn, "maint_work_logs", &log).await?;
    work_event(&txn, o.id, "contribution", json!({ "worker_id": req.worker_id, "task": log.task }), "", user.0.id).await?;
    let out = full(&txn, &scope, o).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct MaterialRequest {
    item: String,
    quantity: f64,
    unit: String,
    #[serde(default)]
    batch: String,
}

async fn add_material(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<MaterialRequest>) -> AppResult<Json<WorkOrderFull>> {
    need(&user, Permission::LogWork)?;
    let scope = Scope::load(&state.db, &user).await?;
    if req.item.trim().is_empty() || req.unit.trim().is_empty() || !(req.quantity > 0.0 && req.quantity.is_finite()) {
        return Err(AppError::bad("Record the material, a quantity above zero and its unit."));
    }
    let txn = state.db.begin().await?;
    let o = order_for(&txn, &scope, id, true).await?;
    if !o.status.is_open() {
        return Err(AppError::bad("This work order is closed."));
    }
    let m = MaterialUse { id: Uuid::new_v4(), work_order_id: o.id, item: req.item.trim().into(), quantity: req.quantity, unit: req.unit.trim().into(), batch: req.batch.trim().into(), recorded_by: Some(user.0.id), recorded_at: Utc::now() };
    insert(&txn, "maint_work_materials", &m).await?;
    let out = full(&txn, &scope, o).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct CompleteRequest {
    #[serde(default)]
    results: String,
    #[serde(default)]
    warranty_until: Option<NaiveDate>,
    #[serde(default)]
    version: i32,
}

/// Work done, waiting for verification. Needs the results (SM-F05) and a
/// recorded contribution: an assignment alone is not proof that anyone worked,
/// and after a failed verification or a reopen the corrective work must be
/// recorded too.
async fn complete(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<CompleteRequest>) -> AppResult<Json<WorkOrderFull>> {
    need(&user, Permission::LogWork)?;
    let scope = Scope::load(&state.db, &user).await?;
    if req.results.trim().is_empty() {
        return Err(AppError::bad("Write the results (and any deviation from the work order) for SM-F05."));
    }
    let txn = state.db.begin().await?;
    let mut o = order_for(&txn, &scope, id, true).await?;
    if o.version != req.version {
        return Err(AppError::Conflict("This work order was changed by someone else. Reload it and try again.".into()));
    }
    if !matches!(o.status, WorkStatus::InProgress | WorkStatus::Mitigated | WorkStatus::FailedVerification | WorkStatus::Assigned) {
        return Err(AppError::bad(format!("A work order that is \u{201c}{}\u{201d} can't be completed.", o.status.label())));
    }
    let since: Option<DateTime<Utc>> = txn
        .query_one(st(
            "SELECT max(at) AS at FROM maint_work_events WHERE work_order_id = $1 AND kind IN ('failed-verification', 'reopened')",
            vec![o.id.into()],
        ))
        .await?
        .and_then(|r| r.try_get::<Option<DateTime<Utc>>>("", "at").ok().flatten());
    let logs = match since {
        Some(t) => super::count(&txn, "SELECT count(*) AS n FROM maint_work_logs WHERE work_order_id = $1 AND recorded_at > $2", vec![o.id.into(), t.into()]).await?,
        None => super::count(&txn, "SELECT count(*) AS n FROM maint_work_logs WHERE work_order_id = $1", vec![o.id.into()]).await?,
    };
    if logs == 0 {
        return Err(AppError::bad(if since.is_some() {
            "Record who did the corrective work (SM-F05) before completing it again."
        } else {
            "Record who actually did the work (SM-F05) before completing it."
        }));
    }
    let from = o.status;
    o.status = WorkStatus::AwaitingVerification;
    o.status_reason.clear();
    o.completed_at = Some(Utc::now());
    o.completed_by = Some(user.0.id);
    o.completion_results = req.results.trim().into();
    o.warranty_until = req.warranty_until.or(o.warranty_until);
    o.version += 1;
    update(&txn, "maint_work_orders", &o, Some(req.version)).await?;
    work_event(&txn, o.id, "completed", json!({ "from": from }), "", user.0.id).await?;
    sync_concerns(&txn, o.id, user.0.id, false).await?;
    let out = full(&txn, &scope, o).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct VerifyRequest {
    verifier_worker_id: Uuid,
    passed: bool,
    #[serde(default)]
    criteria: String,
    #[serde(default)]
    tests: String,
    #[serde(default)]
    remaining_defects: String,
    #[serde(default)]
    follow_up: String,
    #[serde(default)]
    version: i32,
}

/// SM-F06. The verifier must not have done or led the work, and the account
/// recording it must not be the one that marked the work complete. A pass
/// records the criteria and the tests and closes the work order; a fail
/// records what is still wrong and sends it back to work.
async fn verify(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<VerifyRequest>) -> AppResult<Json<WorkOrderFull>> {
    need(&user, Permission::VerifyWork)?;
    let scope = Scope::load(&state.db, &user).await?;
    check_workers(&state.db, &[req.verifier_worker_id]).await?;
    let txn = state.db.begin().await?;
    let mut o = order_for(&txn, &scope, id, true).await?;
    if o.version != req.version {
        return Err(AppError::Conflict("This work order was changed by someone else. Reload it and try again.".into()));
    }
    if o.status != WorkStatus::AwaitingVerification {
        return Err(AppError::bad("Only completed work waiting for verification can be verified."));
    }
    let r = to_row(&txn, &scope, o.clone()).await?;
    if r.contributors.contains(&req.verifier_worker_id) || o.lead_worker_id == Some(req.verifier_worker_id) {
        return Err(AppError::forbidden("The verifier did or led this work. Verification has to be independent."));
    }
    if o.completed_by == Some(user.0.id) {
        return Err(AppError::forbidden("You marked this work complete. Someone else has to record its verification."));
    }
    if req.passed && (req.criteria.trim().is_empty() || req.tests.trim().is_empty()) {
        return Err(AppError::bad("Record the acceptance criteria and the tests done before passing the work."));
    }
    if !req.passed && req.remaining_defects.trim().is_empty() {
        return Err(AppError::bad("Record what is still wrong."));
    }
    let v = Verification {
        id: Uuid::new_v4(),
        work_order_id: o.id,
        verifier_worker_id: req.verifier_worker_id,
        criteria: req.criteria.trim().into(),
        tests: req.tests.trim().into(),
        passed: req.passed,
        remaining_defects: req.remaining_defects.trim().into(),
        follow_up: req.follow_up.trim().into(),
        recorded_by: Some(user.0.id),
        recorded_at: Utc::now(),
    };
    insert(&txn, "maint_verifications", &v).await?;
    o.status = if req.passed { WorkStatus::Closed } else { WorkStatus::FailedVerification };
    o.closed_at = req.passed.then(Utc::now);
    o.status_reason = if req.passed { String::new() } else { req.remaining_defects.trim().into() };
    o.version += 1;
    update(&txn, "maint_work_orders", &o, Some(req.version)).await?;
    work_event(&txn, o.id, if req.passed { "verified" } else { "failed-verification" }, json!({ "verifier_worker_id": req.verifier_worker_id }), &req.remaining_defects, user.0.id)
        .await?;
    sync_concerns(&txn, o.id, user.0.id, false).await?;
    let out = full(&txn, &scope, o).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct ReasonRequest {
    reason: String,
    #[serde(default)]
    version: i32,
}

/// Reopens verified work (the problem came back); the earlier closure stays in
/// the history, and its concerns follow the work again.
async fn reopen(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ReasonRequest>) -> AppResult<Json<WorkOrderFull>> {
    need(&user, Permission::AssignWork)?;
    let scope = Scope::load(&state.db, &user).await?;
    if req.reason.trim().is_empty() {
        return Err(AppError::bad("Say why it is reopened."));
    }
    let txn = state.db.begin().await?;
    let mut o = order_for(&txn, &scope, id, true).await?;
    if o.version != req.version {
        return Err(AppError::Conflict("This work order was changed by someone else. Reload it and try again.".into()));
    }
    if o.status != WorkStatus::Closed {
        return Err(AppError::bad("Only closed work can be reopened."));
    }
    let prior = json!({ "closed_at": o.closed_at, "completed_at": o.completed_at, "results": o.completion_results });
    o.status = WorkStatus::InProgress;
    o.status_reason = req.reason.trim().into();
    o.closed_at = None;
    o.completed_at = None;
    o.completed_by = None;
    o.reopen_count += 1;
    o.version += 1;
    update(&txn, "maint_work_orders", &o, Some(req.version)).await?;
    work_event(&txn, o.id, "reopened", prior, &req.reason, user.0.id).await?;
    for issue in ids(&txn, "SELECT issue_id FROM maint_work_order_issues WHERE work_order_id = $1", o.id, "issue_id").await? {
        concern_event(&txn, issue, "reopened", json!({ "work_order_id": o.id }), &req.reason, user.0.id).await?;
    }
    sync_concerns(&txn, o.id, user.0.id, true).await?;
    let out = full(&txn, &scope, o).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

/// Cancels a work order with its reason; the person cancelling is its approver
/// and needs concern triage rights too. Its concerns go back to their owner
/// (or to Open) when no other work remains on them.
async fn cancel(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ReasonRequest>) -> AppResult<Json<WorkOrderFull>> {
    need(&user, Permission::AssignWork)?;
    need(&user, Permission::ManageIssues)?;
    let scope = Scope::load(&state.db, &user).await?;
    if req.reason.trim().is_empty() {
        return Err(AppError::bad("Say why the work order is cancelled."));
    }
    let txn = state.db.begin().await?;
    let mut o = order_for(&txn, &scope, id, true).await?;
    if o.version != req.version {
        return Err(AppError::Conflict("This work order was changed by someone else. Reload it and try again.".into()));
    }
    if !o.status.is_open() {
        return Err(AppError::bad("This work order is already closed or cancelled."));
    }
    let from = o.status;
    o.status = WorkStatus::Cancelled;
    o.cancel_reason = req.reason.trim().into();
    o.cancel_approved_by = Some(user.0.id);
    o.version += 1;
    update(&txn, "maint_work_orders", &o, Some(req.version)).await?;
    work_event(&txn, o.id, "cancelled", json!({ "from": from }), &req.reason, user.0.id).await?;
    sync_concerns(&txn, o.id, user.0.id, false).await?;
    let out = full(&txn, &scope, o).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct LogQuery {
    worker: Uuid,
}

/// A person's actual maintenance work, for their dossier.
async fn work_logs(State(state): State<AppState>, user: CurrentUser, Query(q): Query<LogQuery>) -> AppResult<Json<Vec<Value>>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let list = state
        .db
        .query_all(st(
            "SELECT jsonb_build_object('log', to_jsonb(l), 'work_order_id', w.id, 'wo_number', w.wo_number, 'title', w.title, 'status', w.status, 'area_id', w.area_id) AS j \
             FROM maint_work_logs l JOIN maint_work_orders w ON w.id = l.work_order_id \
             WHERE l.worker_id = $1 AND ($2::jsonb IS NULL OR w.area_id IN (SELECT jsonb_array_elements_text($2::jsonb)::uuid)) \
             ORDER BY l.started_at DESC LIMIT 500",
            vec![q.worker.into(), scope.sql()],
        ))
        .await?;
    Ok(Json(list.into_iter().filter_map(|r| r.try_get::<Value>("", "j").ok()).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The list's one query returns what `to_row` returns order by order, and
    /// its filters apply before the cap, so an old order is still found.
    #[tokio::test]
    async fn batched_list_matches_one_order_at_a_time() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let (map, area, concern) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let (old, open, closed) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let (lead, crew, logger, other) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        txn.execute_unprepared(&format!(
            "INSERT INTO base_map_versions (id, version_name, orthographic_image_url) VALUES ('{map}', 'Test map', '');
             INSERT INTO spatial_areas (id, base_map_id, name, zone_class) VALUES ('{area}', '{map}', 'Test zone', 'Recreational');
             INSERT INTO decision_alerts (id, area_id, urgency, category, title, issue_description, mitigation_action_taken, status, domain, origin)
                 VALUES ('{concern}', '{area}', 'Standard', 'RoutineUpdate', 'Test concern', '', '', 'OfficeApproved', 'Maintenance', 'Paper');
             INSERT INTO maint_work_orders (id, wo_number, title, priority, status, area_id, lead_worker_id, created_at) VALUES
                 ('{old}', 'TEST-{old}', 'Old order', 'P3', 'InProgress', '{area}', '{lead}', now() - interval '400 days'),
                 ('{open}', 'TEST-{open}', 'Open order', 'P2', 'Assigned', '{area}', NULL, now() - interval '1 day'),
                 ('{closed}', 'TEST-{closed}', 'Closed order', 'P4', 'Closed', '{area}', NULL, now());
             INSERT INTO maint_work_order_issues (work_order_id, issue_id) VALUES ('{old}', '{concern}');
             INSERT INTO maint_work_assignees (work_order_id, worker_id) VALUES ('{old}', '{crew}'), ('{old}', '{lead}'), ('{closed}', '{other}');
             INSERT INTO maint_work_logs (id, work_order_id, worker_id, task, started_at, ended_at) VALUES
                 (gen_random_uuid(), '{old}', '{logger}', 'Fixed', now() - interval '399 days', now() - interval '399 days'),
                 (gen_random_uuid(), '{old}', '{logger}', 'Checked', now() - interval '398 days', now() - interval '398 days'),
                 (gen_random_uuid(), '{old}', '{crew}', 'Helped', now() - interval '398 days', now() - interval '398 days');"
        ))
        .await
        .unwrap();
        let scope = Scope { areas: vec![], allowed: None };
        let here = |q: ListQuery| ListQuery { area: Some(area), ..q };
        let ids = |list: &[WorkOrderRow]| list.iter().map(|r| r.order.id).collect::<Vec<_>>();
        let all = list_rows(&txn, &scope, &here(ListQuery::default()), 2000).await.unwrap();
        assert_eq!(ids(&all), vec![closed, open, old], "newest first");
        for r in &all {
            assert_eq!(*r, to_row(&txn, &scope, r.order.clone()).await.unwrap());
        }
        assert_eq!(all[2].issue_ids, vec![concern]);
        assert_eq!(all[2].contributors.len(), 2, "each person once");
        for (w, want) in [(lead, vec![old]), (crew, vec![old]), (logger, vec![old]), (other, vec![closed])] {
            assert_eq!(ids(&list_rows(&txn, &scope, &here(ListQuery { worker: Some(w), ..Default::default() }), 2000).await.unwrap()), want);
        }
        assert_eq!(ids(&list_rows(&txn, &scope, &here(ListQuery::default()), 1).await.unwrap()), vec![closed], "the cap keeps the newest");
        let older = here(ListQuery { worker: Some(logger), ..Default::default() });
        assert_eq!(ids(&list_rows(&txn, &scope, &older, 1).await.unwrap()), vec![old], "a filter applies before the cap");
        assert_eq!(ids(&list_rows(&txn, &scope, &here(ListQuery { issue: Some(concern), ..Default::default() }), 2000).await.unwrap()), vec![old]);
        assert_eq!(ids(&list_rows(&txn, &scope, &here(ListQuery { status: Some(WorkStatus::Closed), ..Default::default() }), 2000).await.unwrap()), vec![closed]);
        assert_eq!(ids(&list_rows(&txn, &scope, &here(ListQuery { open: true, ..Default::default() }), 2000).await.unwrap()), vec![open, old]);
        let elsewhere = Scope { areas: vec![], allowed: Some([Uuid::new_v4()].into()) };
        assert!(list_rows(&txn, &elsewhere, &here(ListQuery::default()), 2000).await.unwrap().is_empty(), "outside the person's zones");
        txn.rollback().await.unwrap();
    }
}
