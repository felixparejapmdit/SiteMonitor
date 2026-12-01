//! Phase 3: maintenance work orders and individual accountability.
//!
//! Assignment is not participation: only logged contributions (SM-F05) count
//! as work done, and a work order can't be completed without one. Closing
//! needs an independent verifier (SM-F06) who neither did nor led the work,
//! recorded by someone other than the person who completed it. Failed work
//! goes back; reopening keeps the history; cancelling needs a reason and an
//! approver. Linked concerns follow their work orders' status.

use std::collections::HashSet;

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

use super::concerns::{concern_for, event as concern_event};
use super::foundation::READERS;
use super::{exists, insert, need, need_any, next_seq, notify, row, rows, st, update, update_where, Scope};
use crate::error::{AppError, AppResult};
use crate::state::{AppState, CurrentUser};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/maintenance/work-orders", get(list).post(create))
        .route("/maintenance/work-orders/{id}", get(detail))
        .route("/maintenance/work-orders/{id}/status", post(move_status))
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
    let issue_ids = ids(db, "SELECT issue_id FROM maint_work_order_issues WHERE work_order_id = $1", o.id, "issue_id").await?;
    let assignees = ids(db, "SELECT worker_id FROM maint_work_assignees WHERE work_order_id = $1", o.id, "worker_id").await?;
    let mut contributors = ids(db, "SELECT DISTINCT worker_id FROM maint_work_logs WHERE work_order_id = $1", o.id, "worker_id").await?;
    contributors.sort();
    Ok(WorkOrderRow { area_label: scope.label(o.area_id), order: o, issue_ids, assignees, contributors })
}

async fn work_event(db: &impl ConnectionTrait, wo: Uuid, kind: &str, detail: Value, reason: &str, actor: Uuid) -> AppResult<()> {
    let e = WorkEvent { id: Uuid::new_v4(), work_order_id: wo, kind: kind.into(), detail, reason: reason.trim().into(), actor: Some(actor), at: Utc::now() };
    insert(db, "maint_work_events", &e).await
}

/// Each linked concern takes its status from all of its work orders.
async fn sync_concerns(db: &impl ConnectionTrait, scope: &Scope, wo: Uuid, actor: Uuid) -> AppResult<()> {
    for issue in ids(db, "SELECT issue_id FROM maint_work_order_issues WHERE work_order_id = $1", wo, "issue_id").await? {
        let c = concern_for(db, scope, issue).await?;
        let statuses: Vec<WorkStatus> = rows::<WorkOrder>(
            db,
            "SELECT to_jsonb(w) AS j FROM maint_work_orders w JOIN maint_work_order_issues l ON l.work_order_id = w.id WHERE l.issue_id = $1",
            vec![issue.into()],
        )
        .await?
        .into_iter()
        .map(|w| w.status)
        .collect();
        let next = concern_status_from(&statuses, c.detail.status);
        if next != c.detail.status {
            let mut d = c.detail.clone();
            let expect = d.version;
            d.status = next;
            d.closed_at = if next == ConcernStatus::Closed { Some(Utc::now()) } else { None };
            d.version += 1;
            update_where(db, "maint_concern_details", "issue_id", issue, &d, expect).await?;
            concern_event(db, issue, "status", json!({ "from": c.detail.status, "to": next, "work_order_id": wo }), "", actor).await?;
        }
    }
    Ok(())
}

#[derive(Deserialize, Default)]
struct ListQuery {
    status: Option<WorkStatus>,
    worker: Option<Uuid>,
    area: Option<Uuid>,
    issue: Option<Uuid>,
}

/// Work orders, filtered by status, person (assigned or contributed), area or concern.
async fn list(State(state): State<AppState>, user: CurrentUser, Query(q): Query<ListQuery>) -> AppResult<Json<Vec<WorkOrderRow>>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let all: Vec<WorkOrder> = rows(&state.db, "SELECT to_jsonb(x) AS j FROM maint_work_orders x ORDER BY created_at DESC LIMIT 2000", vec![]).await?;
    let within = q.area.map(|a| scope.subtree(a));
    let mut out = vec![];
    for o in all.into_iter().filter(|o| scope.sees(o.area_id) && q.status.map_or(true, |s| s == o.status) && within.as_ref().map_or(true, |w| w.contains(&o.area_id))) {
        let r = to_row(&state.db, &scope, o).await?;
        if q.worker.is_some_and(|w| !r.assignees.contains(&w) && !r.contributors.contains(&w) && r.order.lead_worker_id != Some(w)) {
            continue;
        }
        if q.issue.is_some_and(|i| !r.issue_ids.contains(&i)) {
            continue;
        }
        out.push(r);
    }
    Ok(Json(out))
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
    let mut concerns = vec![];
    for i in req.issue_ids.iter().collect::<HashSet<_>>() {
        let c = concern_for(&txn, &scope, *i).await?;
        if !c.detail.status.is_active() {
            return Err(AppError::bad(format!("\u{201c}{}\u{201d} is closed.", c.title)));
        }
        concerns.push(c);
    }
    let area = concerns[0].area_id;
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
    sync_concerns(&txn, &scope, o.id, user.0.id).await?;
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
    sync_concerns(&txn, &scope, o.id, user.0.id).await?;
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
    warranty_until: Option<NaiveDate>,
    #[serde(default)]
    version: i32,
}

/// Work done, waiting for verification. Needs at least one recorded
/// contribution: an assignment alone is not proof that anyone worked.
async fn complete(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<CompleteRequest>) -> AppResult<Json<WorkOrderFull>> {
    need(&user, Permission::LogWork)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let mut o = order_for(&txn, &scope, id, true).await?;
    if o.version != req.version {
        return Err(AppError::Conflict("This work order was changed by someone else. Reload it and try again.".into()));
    }
    if !matches!(o.status, WorkStatus::InProgress | WorkStatus::Mitigated | WorkStatus::FailedVerification | WorkStatus::Assigned) {
        return Err(AppError::bad(format!("A work order that is \u{201c}{}\u{201d} can't be completed.", o.status.label())));
    }
    let logs = super::count(&txn, "SELECT count(*) AS n FROM maint_work_logs WHERE work_order_id = $1", vec![o.id.into()]).await?;
    if logs == 0 {
        return Err(AppError::bad("Record who actually did the work (SM-F05) before completing it."));
    }
    let from = o.status;
    o.status = WorkStatus::AwaitingVerification;
    o.status_reason.clear();
    o.completed_at = Some(Utc::now());
    o.completed_by = Some(user.0.id);
    o.warranty_until = req.warranty_until.or(o.warranty_until);
    o.version += 1;
    update(&txn, "maint_work_orders", &o, Some(req.version)).await?;
    work_event(&txn, o.id, "completed", json!({ "from": from }), "", user.0.id).await?;
    sync_concerns(&txn, &scope, o.id, user.0.id).await?;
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
/// recording it must not be the one that marked the work complete. Pass
/// closes the work order; fail sends it back to work.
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
    sync_concerns(&txn, &scope, o.id, user.0.id).await?;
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

/// Reopens verified work (the problem came back); the earlier closure stays in the history.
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
    let prior = json!({ "closed_at": o.closed_at, "completed_at": o.completed_at });
    o.status = WorkStatus::InProgress;
    o.status_reason = req.reason.trim().into();
    o.closed_at = None;
    o.completed_at = None;
    o.completed_by = None;
    o.reopen_count += 1;
    o.version += 1;
    update(&txn, "maint_work_orders", &o, Some(req.version)).await?;
    work_event(&txn, o.id, "reopened", prior, &req.reason, user.0.id).await?;
    // The concern comes back with its work.
    for issue in ids(&txn, "SELECT issue_id FROM maint_work_order_issues WHERE work_order_id = $1", o.id, "issue_id").await? {
        txn.execute(st("UPDATE maint_concern_details SET status = 'InProgress', closed_at = NULL, version = version + 1 WHERE issue_id = $1", vec![issue.into()])).await?;
        concern_event(&txn, issue, "reopened", json!({ "work_order_id": o.id }), &req.reason, user.0.id).await?;
    }
    let out = full(&txn, &scope, o).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

/// Cancels a work order with its reason; the person cancelling is its approver
/// and needs concern triage rights too.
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
    sync_concerns(&txn, &scope, o.id, user.0.id).await?;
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
            "SELECT jsonb_build_object('log', to_jsonb(l), 'wo_number', w.wo_number, 'title', w.title, 'status', w.status, 'area_id', w.area_id) AS j \
             FROM maint_work_logs l JOIN maint_work_orders w ON w.id = l.work_order_id WHERE l.worker_id = $1 ORDER BY l.started_at DESC LIMIT 500",
            vec![q.worker.into()],
        ))
        .await?;
    Ok(Json(
        list.into_iter()
            .filter_map(|r| r.try_get::<Value>("", "j").ok())
            .filter(|v| v["area_id"].as_str().and_then(|s| Uuid::parse_str(s).ok()).is_some_and(|a| scope.sees(a)))
            .collect(),
    ))
}
