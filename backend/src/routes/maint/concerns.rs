//! Maintenance concerns (SM-F02) in the one shared issue registry.
//!
//! A concern is a `decision_alerts` row with no project, domain Maintenance
//! and origin Paper, plus its maintenance details. It is handled internally
//! and never published automatically: authorized staff can send it to the
//! owner's decision queue, and the owner's answer never closes the work.

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, NaiveDate, Utc};
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::Deserialize;
use serde_json::{json, Value};
use shared::maintenance::*;
use shared::Permission;
use uuid::Uuid;

use super::foundation::READERS;
use super::{count, exists, insert, need, need_any, notify, row, rows, st, text_of, Scope};
use crate::error::{AppError, AppResult};
use crate::state::{AppState, CurrentUser};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/maintenance/concerns", get(list).post(create))
        .route("/maintenance/concerns/suggest", get(suggest))
        .route("/maintenance/concerns/{id}", get(detail))
        .route("/maintenance/concerns/{id}/triage", post(triage))
        .route("/maintenance/concerns/{id}/to-owner", post(to_owner))
        .route("/maintenance/concerns/{id}/close", post(close))
}

/// Rows from the registry joined with their maintenance details.
const SELECT: &str = "SELECT jsonb_build_object(
    'id', d.id, 'area_id', d.area_id, 'title', d.title, 'description', d.issue_description, 'created_at', d.created_at,
    'decision_status', CASE WHEN d.work_item_id IS NULL THEN NULL ELSE d.status END,
    'detail', to_jsonb(c),
    'observations', (SELECT count(*) FROM maint_inspection_answers a WHERE a.issue_id = d.id)) AS j
  FROM decision_alerts d JOIN maint_concern_details c ON c.issue_id = d.id WHERE d.domain = 'Maintenance'";

#[derive(Deserialize)]
struct Raw {
    id: Uuid,
    area_id: Uuid,
    title: String,
    description: String,
    created_at: DateTime<Utc>,
    decision_status: Option<String>,
    detail: ConcernDetail,
    observations: i64,
}

fn concern(scope: &Scope, r: Raw) -> Concern {
    Concern {
        area_label: scope.label(r.area_id),
        id: r.id,
        area_id: r.area_id,
        title: r.title,
        description: r.description,
        created_at: r.created_at,
        detail: r.detail,
        observations: r.observations,
        decision_status: r.decision_status,
    }
}

/// One concern (out-of-scope looks exactly like missing).
pub(crate) async fn concern_for(db: &impl ConnectionTrait, scope: &Scope, id: Uuid) -> AppResult<Concern> {
    let raw: Raw = row(db, &format!("{SELECT} AND d.id = $1"), vec![id.into()]).await?.ok_or_else(|| AppError::not_found("concern"))?;
    if !scope.sees(raw.area_id) {
        return Err(AppError::not_found("concern"));
    }
    Ok(concern(scope, raw))
}

pub(crate) async fn event(db: &impl ConnectionTrait, issue: Uuid, kind: &str, detail: Value, reason: &str, actor: Uuid) -> AppResult<()> {
    let e = ConcernEvent { id: Uuid::new_v4(), issue_id: issue, kind: kind.into(), detail, reason: reason.trim().into(), actor: Some(actor), at: Utc::now() };
    insert(db, "maint_concern_events", &e).await
}

/// Creates a concern in the shared registry inside the caller's transaction.
pub(crate) async fn create_concern(db: &impl ConnectionTrait, scope: &Scope, req: &NewConcern, source_inspection: Option<Uuid>, actor: Uuid) -> AppResult<Uuid> {
    let area = req.area_id.ok_or_else(|| AppError::bad("Pick the zone or sub-zone."))?;
    scope.writable(area)?;
    let title = req.title.trim();
    if title.is_empty() || title.chars().count() > 200 {
        return Err(AppError::bad("Give the concern a short title (up to 200 characters)."));
    }
    let priority = req.priority.ok_or_else(|| AppError::bad("Choose the suggested priority from the slip."))?;
    if let Some(w) = req.reporter_worker_id {
        if !exists(db, "workers", w).await? {
            return Err(AppError::bad("Pick the reporter from Personnel, or type the name as written."));
        }
    }
    if let Some(a) = req.asset_id {
        if !exists(db, "assets", a).await? {
            return Err(AppError::bad("That equipment doesn't exist."));
        }
    }
    let serial = req.f02_serial.trim().to_uppercase();
    if !serial.is_empty() && count(db, "SELECT count(*) AS n FROM maint_concern_details WHERE f02_serial = $1", vec![serial.clone().into()]).await? > 0 {
        return Err(AppError::Conflict(format!("Concern slip {serial} is already encoded. Link to it instead.")));
    }
    let now = Utc::now();
    for (label, t) in [("discovery", req.discovered_at), ("notification", req.notified_at), ("receipt", req.received_at)] {
        if t.is_some_and(|t| t > now + chrono::Duration::minutes(5)) {
            return Err(AppError::bad(format!("The {label} time can't be in the future.")));
        }
    }
    let id = Uuid::new_v4();
    let urgency = match priority {
        Priority::P1 => "Urgent",
        Priority::P2 => "High",
        _ => "Standard",
    };
    let category = if req.asset_id.is_some() { "EquipmentBreakdown" } else { "RoutineUpdate" };
    db.execute(st(
        "INSERT INTO decision_alerts (id, work_item_id, area_id, urgency, category, title, issue_description, mitigation_action_taken, \
         option_a_label, option_b_label, status, created_at, resolved_at, photo_url, reported_by, office_note, domain, origin) \
         VALUES ($1, NULL, $2, $3, $4, $5, $6, $7, NULL, NULL, 'OfficeApproved', now(), NULL, NULL, NULL, NULL, 'Maintenance', 'Paper')",
        vec![id.into(), area.into(), urgency.into(), category.into(), title.into(), req.description.trim().into(), req.immediate_action.trim().into()],
    ))
    .await?;
    let d = ConcernDetail {
        issue_id: id,
        priority,
        category: req.category.trim().into(),
        location_detail: req.location_detail.trim().into(),
        asset_id: req.asset_id,
        reporter_worker_id: req.reporter_worker_id,
        reporter_name: req.reporter_name.trim().into(),
        discovered_at: req.discovered_at,
        immediate_action: req.immediate_action.trim().into(),
        notified: req.notified.trim().into(),
        notified_at: req.notified_at,
        f02_serial: serial.clone(),
        source_inspection_id: source_inspection,
        received_at: req.received_at,
        encoded_by: Some(actor),
        encoded_at: now,
        status: ConcernStatus::Open,
        owner_worker_id: None,
        owner_department: String::new(),
        target_date: None,
        closed_at: None,
        related_f01_serial: req.related_f01_serial.trim().to_uppercase(),
        reviewer_name: req.reviewer_name.trim().into(),
        disposition: String::new(),
        disposition_reason: String::new(),
        version: 0,
    };
    insert(db, "maint_concern_details", &d).await?;
    let source = if source_inspection.is_some() { "SM-F01 defect" } else { "SM-F02 slip" };
    event(db, id, "created", json!({ "source": source, "f02_serial": serial, "priority": priority }), "", actor).await?;
    Ok(id)
}

#[derive(Deserialize, Default)]
struct ListQuery {
    status: Option<ConcernStatus>,
    /// true: every active concern. false: closed and cancelled ones, newest
    /// first, a page of `HISTORY_PAGE` at a time. Unset: all of them.
    active: Option<bool>,
    /// History paging: `<created_at>,<id>` of the last concern on the page before.
    before: Option<String>,
}

const HISTORY_PAGE: i64 = 200;

/// `<created_at>,<id>`, as the previous page's last concern has them.
fn cursor(s: &str) -> Option<(DateTime<Utc>, Uuid)> {
    let (at, id) = s.rsplit_once(',')?;
    Some((at.trim().parse().ok()?, id.trim().parse().ok()?))
}

async fn list(State(state): State<AppState>, user: CurrentUser, Query(q): Query<ListQuery>) -> AppResult<Json<Vec<Concern>>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    Ok(Json(page(&state.db, &scope, &q).await?))
}

/// The status, the person's zones and the history cursor apply in SQL.
async fn page(db: &impl ConnectionTrait, scope: &Scope, q: &ListQuery) -> AppResult<Vec<Concern>> {
    let history = q.active == Some(false);
    let before = match q.before.as_deref() {
        None => None,
        Some(_) if !history => return Err(AppError::bad("Only the closed concerns (active=false) come a page at a time.")),
        Some(c) => Some(cursor(c).ok_or_else(|| AppError::bad("`before` is the last concern's created_at and id, separated by a comma."))?),
    };
    let sql = format!(
        "{SELECT} AND ($1::text IS NULL OR c.status = $1) AND ($2::boolean IS NULL OR (c.status NOT IN ('Closed', 'Cancelled')) = $2) \
         AND ($3::jsonb IS NULL OR d.area_id IN (SELECT jsonb_array_elements_text($3::jsonb)::uuid)) \
         AND ($4::timestamptz IS NULL OR (d.created_at, d.id) < ($4::timestamptz, $5::uuid)) {}",
        if history { format!("ORDER BY d.created_at DESC, d.id DESC LIMIT {HISTORY_PAGE}") } else { String::new() }
    );
    let mut out: Vec<Concern> = rows::<Raw>(db, &sql, vec![text_of(q.status), q.active.into(), scope.sql(), before.map(|b| b.0).into(), before.map(|b| b.1).into()])
        .await?
        .into_iter()
        .map(|r| concern(scope, r))
        .collect();
    if !history {
        out.sort_by(|a, b| {
            (!a.detail.status.is_active(), a.detail.priority, std::cmp::Reverse(a.created_at)).cmp(&(!b.detail.status.is_active(), b.detail.priority, std::cmp::Reverse(b.created_at)))
        });
    }
    Ok(out)
}

/// Encodes an SM-F02 slip (or a concern the office records itself).
async fn create(State(state): State<AppState>, user: CurrentUser, Json(req): Json<NewConcern>) -> AppResult<Json<Concern>> {
    need(&user, Permission::EncodeInspections)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let id = create_concern(&txn, &scope, &req, None, user.0.id).await?;
    let c = concern_for(&txn, &scope, id).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(c))
}

#[derive(Deserialize)]
struct SuggestQuery {
    area_id: Uuid,
    asset_id: Option<Uuid>,
}

/// Open concerns at the same place or on the same equipment: possible
/// duplicates for a person to confirm (never linked automatically).
async fn suggest(State(state): State<AppState>, user: CurrentUser, Query(q): Query<SuggestQuery>) -> AppResult<Json<Vec<Concern>>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let mut near = vec![q.area_id];
    near.extend(scope.parent(q.area_id));
    // Newest first; a person reads a few, so the list stops at 50.
    let sql = format!(
        "{SELECT} AND c.status NOT IN ('Closed', 'Cancelled') \
         AND ($1::jsonb IS NULL OR d.area_id IN (SELECT jsonb_array_elements_text($1::jsonb)::uuid)) \
         AND (d.area_id IN (SELECT jsonb_array_elements_text($2::jsonb)::uuid) OR ($3::uuid IS NOT NULL AND c.asset_id = $3)) \
         ORDER BY d.created_at DESC, d.id DESC LIMIT 50"
    );
    Ok(Json(rows::<Raw>(&state.db, &sql, vec![scope.sql(), json!(near).into(), q.asset_id.into()]).await?.into_iter().map(|r| concern(&scope, r)).collect()))
}

async fn detail(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<ConcernFull>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let concern = concern_for(&state.db, &scope, id).await?;
    let events = rows(&state.db, "SELECT to_jsonb(x) AS j FROM maint_concern_events x WHERE issue_id = $1 ORDER BY at", vec![id.into()]).await?;
    let observations = rows(
        &state.db,
        "SELECT jsonb_build_object('inspection_id', i.id, 'serial', f.serial, 'item_key', a.item_key, 'observation', a.observation, \
         'location_detail', a.location_detail, 'inspected_at', i.started_at) AS j \
         FROM maint_inspection_answers a JOIN maint_inspections i ON i.id = a.inspection_id JOIN maint_forms f ON f.id = i.form_id \
         WHERE a.issue_id = $1 ORDER BY i.started_at NULLS LAST",
        vec![id.into()],
    )
    .await?;
    Ok(Json(ConcernFull { concern, events, observations }))
}

#[derive(Deserialize)]
struct TriageRequest {
    priority: Priority,
    #[serde(default)]
    owner_worker_id: Option<Uuid>,
    #[serde(default)]
    owner_department: String,
    #[serde(default)]
    target_date: Option<NaiveDate>,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    version: i32,
}

/// Priority, owner and target date. Changing the priority or an existing
/// target needs a reason; before and after go in the history. Waiting never
/// resets the concern's age (it counts from when it was reported).
async fn triage(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<TriageRequest>) -> AppResult<Json<Concern>> {
    need(&user, Permission::ManageIssues)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let c = concern_for(&txn, &scope, id).await?;
    let mut d = c.detail.clone();
    if d.version != req.version {
        return Err(AppError::Conflict("This concern was changed by someone else. Reload it and try again.".into()));
    }
    if !d.status.is_active() {
        return Err(AppError::bad("This concern is closed."));
    }
    if let Some(w) = req.owner_worker_id {
        if !exists(&txn, "workers", w).await? {
            return Err(AppError::bad("Pick the responsible person from Personnel."));
        }
    }
    let reason = req.reason.trim();
    if req.priority != d.priority && reason.is_empty() {
        return Err(AppError::bad("Say why the priority changes."));
    }
    if d.target_date.is_some() && req.target_date != d.target_date && reason.is_empty() {
        return Err(AppError::bad("Revising a target date needs a reason (kept in the history)."));
    }
    let before = json!({ "priority": d.priority, "owner_worker_id": d.owner_worker_id, "owner_department": d.owner_department, "target_date": d.target_date, "status": d.status });
    d.priority = req.priority;
    d.owner_worker_id = req.owner_worker_id;
    d.owner_department = req.owner_department.trim().into();
    d.target_date = req.target_date;
    if d.status == ConcernStatus::Open && (d.owner_worker_id.is_some() || !d.owner_department.is_empty()) {
        d.status = ConcernStatus::Assigned;
    }
    let after = json!({ "priority": d.priority, "owner_worker_id": d.owner_worker_id, "owner_department": d.owner_department, "target_date": d.target_date, "status": d.status });
    let expect = d.version;
    d.version += 1;
    super::update_where(&txn, "maint_concern_details", "issue_id", id, &d, expect).await?;
    event(&txn, id, "triage", json!({ "before": before, "after": after }), reason, user.0.id).await?;
    let out = concern_for(&txn, &scope, id).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct ToOwner {
    work_item_id: Uuid,
    reason: String,
}

/// Puts the concern into the existing owner-decision review queue, linked to
/// a project. The office still reviews and publishes it there; the owner's
/// answer is information for the concern, never its closure.
async fn to_owner(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ToOwner>) -> AppResult<Json<Concern>> {
    need(&user, Permission::ManageIssues)?;
    need(&user, Permission::PublishDecisions)?;
    if req.reason.trim().is_empty() {
        return Err(AppError::bad("Say why the owner needs to decide."));
    }
    user.require_job(&state.db, req.work_item_id).await?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    concern_for(&txn, &scope, id).await?;
    let n = txn
        .execute(st(
            "UPDATE decision_alerts SET work_item_id = $2, status = 'DraftInAdminQueue' WHERE id = $1 AND work_item_id IS NULL",
            vec![id.into(), req.work_item_id.into()],
        ))
        .await?
        .rows_affected();
    if n == 0 {
        return Err(AppError::Conflict("This concern is already in the owner's decision queue.".into()));
    }
    event(&txn, id, "sent-to-owner-queue", json!({ "work_item_id": req.work_item_id }), &req.reason, user.0.id).await?;
    let out = concern_for(&txn, &scope, id).await?;
    txn.commit().await?;
    notify(&state).await;
    state.hub.changed(&[shared::ws::DataScope::Decisions]).await;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct CloseRequest {
    disposition: String,
    reason: String,
    #[serde(default)]
    version: i32,
}

/// Closes a concern without a work order by an authorized disposition
/// (duplicate, not a defect, resolved without a work order, no longer
/// applicable), with the reason. The person closing it is recorded as the
/// approver in the history. A concern with live work can't be closed this way.
async fn close(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<CloseRequest>) -> AppResult<Json<Concern>> {
    need(&user, Permission::ManageIssues)?;
    let scope = Scope::load(&state.db, &user).await?;
    if !DISPOSITIONS.contains(&req.disposition.as_str()) {
        return Err(AppError::bad("Pick how the concern is closed."));
    }
    let reason = req.reason.trim();
    if reason.is_empty() {
        return Err(AppError::bad("Say why it is closed this way (kept in the history)."));
    }
    let txn = state.db.begin().await?;
    // Locked before the checks, so a work order created or closed at the same time is seen.
    txn.execute(st("SELECT 1 FROM maint_concern_details WHERE issue_id = $1 FOR UPDATE", vec![id.into()])).await?;
    let c = concern_for(&txn, &scope, id).await?;
    let mut d = c.detail.clone();
    if d.version != req.version {
        return Err(AppError::Conflict("This concern was changed by someone else. Reload it and try again.".into()));
    }
    if !d.status.is_active() {
        return Err(AppError::bad("This concern is already closed."));
    }
    let live = count(
        &txn,
        "SELECT count(*) AS n FROM maint_work_orders w JOIN maint_work_order_issues l ON l.work_order_id = w.id WHERE l.issue_id = $1 AND w.status NOT IN ('Closed', 'Cancelled')",
        vec![id.into()],
    )
    .await?;
    if live > 0 {
        return Err(AppError::bad("Its work orders are still open. Finish or cancel them first."));
    }
    let before = d.status;
    d.status = if matches!(req.disposition.as_str(), "Duplicate" | "Not a defect") { ConcernStatus::Cancelled } else { ConcernStatus::Closed };
    d.disposition = req.disposition.clone();
    d.disposition_reason = reason.into();
    d.closed_at = Some(Utc::now());
    let expect = d.version;
    d.version += 1;
    super::update_where(&txn, "maint_concern_details", "issue_id", id, &d, expect).await?;
    event(&txn, id, "disposition", json!({ "disposition": req.disposition, "from": before, "to": d.status }), reason, user.0.id).await?;
    let out = concern_for(&txn, &scope, id).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_history_cursor_is_the_last_concerns_time_and_id() {
        let id = Uuid::new_v4();
        let at: DateTime<Utc> = "2026-12-05T20:42:20.343941Z".parse().unwrap();
        assert_eq!(cursor(&format!("2026-12-05T20:42:20.343941Z,{id}")), Some((at, id)));
        assert_eq!(cursor(&format!("2026-12-06T04:42:20.343941+08:00,{id}")), Some((at, id)));
        assert_eq!(cursor("yesterday"), None);
        assert_eq!(cursor(&format!("yesterday,{id}")), None);
        assert_eq!(cursor("2026-12-05T20:42:20Z,not-an-id"), None);
    }

    /// Every active concern at once; the closed ones newest first, a page at a
    /// time, the cursor keeping concerns that share a timestamp apart by id.
    #[tokio::test]
    async fn closed_concerns_page_by_time_then_id() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let (map, area) = (Uuid::new_v4(), Uuid::new_v4());
        let (open, a, b, older) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let mut sql = format!(
            "INSERT INTO base_map_versions (id, version_name, orthographic_image_url) VALUES ('{map}', 'Test map', '');
             INSERT INTO spatial_areas (id, base_map_id, name, zone_class) VALUES ('{area}', '{map}', 'Test zone', 'Recreational');"
        );
        for (id, status, at) in [(open, "Open", "now()"), (a, "Closed", "'2026-01-02T03:04:05Z'"), (b, "Cancelled", "'2026-01-02T03:04:05Z'"), (older, "Closed", "'2026-01-01T00:00:00Z'")] {
            sql.push_str(&format!(
                "INSERT INTO decision_alerts (id, area_id, urgency, category, title, issue_description, mitigation_action_taken, status, created_at, domain, origin)
                     VALUES ('{id}', '{area}', 'Standard', 'RoutineUpdate', 'Test concern', '', '', 'OfficeApproved', {at}, 'Maintenance', 'Paper');
                 INSERT INTO maint_concern_details (issue_id, priority, status) VALUES ('{id}', 'P3', '{status}');"
            ));
        }
        txn.execute_unprepared(&sql).await.unwrap();
        let scope = Scope { areas: vec![], allowed: Some([area].into()) };
        let ids = |list: Vec<Concern>| list.into_iter().map(|c| c.id).collect::<Vec<_>>();
        let q = |active: Option<bool>, before: Option<String>| ListQuery { status: None, active, before };
        assert_eq!(ids(page(&txn, &scope, &q(Some(true), None)).await.unwrap()), vec![open]);
        assert_eq!(ids(page(&txn, &scope, &q(None, None)).await.unwrap()).len(), 4);
        let (first, second) = if a > b { (a, b) } else { (b, a) };
        assert_eq!(ids(page(&txn, &scope, &q(Some(false), None)).await.unwrap()), vec![first, second, older]);
        let after_first = Some(format!("2026-01-02T03:04:05Z,{first}"));
        assert_eq!(ids(page(&txn, &scope, &q(Some(false), after_first)).await.unwrap()), vec![second, older], "same time, smaller id");
        let after_older = Some(format!("2026-01-01T00:00:00Z,{older}"));
        assert!(page(&txn, &scope, &q(Some(false), after_older)).await.unwrap().is_empty());
        assert!(page(&txn, &scope, &q(Some(false), Some("yesterday".into()))).await.is_err());
        assert!(page(&txn, &scope, &q(Some(true), Some(format!("2026-01-01T00:00:00Z,{older}")))).await.is_err(), "only the history pages");
        txn.rollback().await.unwrap();
    }
}
