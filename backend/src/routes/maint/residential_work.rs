//! Phase 11A: native Residential work orders, plan conversion and reconciliation.
//!
//! Imported work is read-only history: a person can only confirm it. Native work has its own lifecycle
//! (`shared::residential_work::check_transition`), a version for optimistic locking (a stale version is a 409) and
//! an audit row for every change. Nothing is linked to a plan until a person decides.

use std::collections::{HashMap, HashSet};

use axum::extract::{Path, Query, State};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::Deserialize;
use serde_json::{json, Value};
use shared::residential_work::*;
use shared::Permission;
use uuid::Uuid;

use super::residential::{audit, in_reach, require_reach, seal_text, writable_zone, VISIBLE};
use super::{need, need_any, notify, row, rows, st, Scope};
use crate::error::{AppError, AppResult};
use crate::services::residential_alerts::{PLAN_UNRESOLVED, TASK_DONE};
use crate::state::{AppState, CurrentUser};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/maintenance/residential/work-orders", post(create))
        .route("/maintenance/residential/work-orders/{id}", patch(update))
        .route("/maintenance/residential/work-orders/{id}/transition", post(transition))
        .route("/maintenance/residential/work-orders/{id}/tasks/{task_id}/done", post(task_done))
        .route("/maintenance/residential/plans/{id}/convert", post(convert))
        .route("/maintenance/residential/plans/reconcile", post(reconcile))
        .route("/maintenance/residential/plans/matches", get(matches))
        .route("/maintenance/residential/plans/matches/{id}/decide", post(decide))
}

/// A work order as the API shows it (no personal text: notes and reasons stay sealed).
pub(crate) fn view_select() -> String {
    format!("SELECT jsonb_build_object('id', r.id, 'zone_id', r.zone_id, 'origin', r.origin, 'lifecycle', r.lifecycle, 'version', r.version, 'zone_wide', r.zone_wide, \
    'activity_type_id', r.activity_type_id, 'scheduled_date', r.scheduled_date, 'estimated_minutes', r.estimated_minutes, 'actual_start', r.actual_start, 'actual_end', r.actual_end, \
    'room_ids', COALESCE((SELECT jsonb_agg(w.room_id ORDER BY w.ordinal) FROM res_work_order_rooms w WHERE w.work_order_id = r.id AND w.room_id IS NOT NULL), '[]'::jsonb), \
    'assignee_ids', r.assignee_ids, 'from_plan_id', r.from_plan_id, \
    'tasks', COALESCE((SELECT jsonb_agg(jsonb_build_object('id', t.id, 'label', COALESCE(t.label, ''), 'sort_order', COALESCE(t.sort_order, 0), 'done', ({TASK_DONE}), 'done_at', t.done_at) \
        ORDER BY t.sort_order, t.id) FROM res_work_order_tasks t WHERE t.work_order_id = r.id), '[]'::jsonb), \
    'verified', r.verified_at IS NOT NULL) AS j")
}

fn view_sql() -> String {
    format!("{} FROM res_work_orders r WHERE r.id = $1", view_select())
}

async fn view(db: &impl ConnectionTrait, id: Uuid) -> AppResult<WorkOrderView> {
    row(db, &view_sql(), vec![id.into()]).await?.ok_or_else(|| AppError::not_found("work order"))
}

pub(crate) fn changed(what: &str) -> AppError {
    AppError::Conflict(format!("Someone else changed this {what}. Reload it and try again."))
}

// ------------------------------------------------------------------ checks on what a request names

/// Rooms must belong to the zone; assignees must be people on the Residential roster.
async fn check_refs(db: &impl ConnectionTrait, zone: Uuid, activity: Option<Uuid>, rooms: &[Uuid], assignees: &[Uuid]) -> AppResult<()> {
    if let Some(a) = activity {
        if super::count(db, "SELECT count(*) AS n FROM res_activity_types WHERE id = $1", vec![a.into()]).await? == 0 {
            return Err(AppError::bad("That activity isn't in the catalogue."));
        }
    }
    let room_set: HashSet<_> = rooms.iter().collect();
    if room_set.len() != rooms.len() {
        return Err(AppError::bad("A room is listed twice."));
    }
    if !rooms.is_empty() && super::count(db, "SELECT count(*) AS n FROM res_rooms WHERE zone_id = $1 AND id IN (SELECT jsonb_array_elements_text($2::jsonb)::uuid)", vec![zone.into(), json!(rooms).into()]).await? != rooms.len() as i64 {
        return Err(AppError::bad("Every room must belong to the zone."));
    }
    let people: HashSet<_> = assignees.iter().collect();
    if people.len() != assignees.len() {
        return Err(AppError::bad("A person is listed twice."));
    }
    if !assignees.is_empty() && super::count(db, "SELECT count(*) AS n FROM res_people WHERE id IN (SELECT jsonb_array_elements_text($1::jsonb)::uuid)", vec![json!(assignees).into()]).await? != assignees.len() as i64 {
        return Err(AppError::bad("Every assignee must be on the Residential roster."));
    }
    Ok(())
}

async fn set_rooms(db: &impl ConnectionTrait, order: Uuid, rooms: &[Uuid]) -> AppResult<()> {
    db.execute(st("DELETE FROM res_work_order_rooms WHERE work_order_id = $1", vec![order.into()])).await?;
    for (i, room) in rooms.iter().enumerate() {
        // The room's own sealed label is copied as the raw label.
        db.execute(st(
            "INSERT INTO res_work_order_rooms (work_order_id, ordinal, room_id, room_raw_sealed) SELECT $1::uuid, $2::int, rm.id, rm.label_sealed FROM res_rooms rm WHERE rm.id = $3",
            vec![order.into(), (i as i32).into(), (*room).into()],
        ))
        .await?;
    }
    Ok(())
}

fn tidy(labels: &[String]) -> AppResult<Vec<String>> {
    let out: Vec<String> = labels.iter().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    if out.len() > 60 || out.iter().any(|l| l.chars().count() > 200) {
        return Err(AppError::bad("A checklist holds at most 60 tasks of 200 characters each."));
    }
    Ok(out)
}

/// The checklist of a new order: custom tasks, else the activity's presets, in their order.
async fn set_tasks(db: &impl ConnectionTrait, order: Uuid, activity: Option<Uuid>, custom: &[String]) -> AppResult<()> {
    let labels: Vec<String> = if custom.is_empty() {
        match activity {
            Some(a) => rows::<Value>(db, "SELECT to_jsonb(coalesce(label, '')) AS j FROM res_task_presets WHERE activity_type_id = $1 AND coalesce(label, '') <> '' ORDER BY sort_order NULLS LAST, source_id", vec![a.into()])
                .await?
                .into_iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect(),
            None => vec![],
        }
    } else {
        custom.to_vec()
    };
    for (i, label) in labels.iter().enumerate() {
        db.execute(st(
            "INSERT INTO res_work_order_tasks (work_order_id, label, sort_order, status, origin) VALUES ($1, $2, $3, 'pending', 'native')",
            vec![order.into(), label.clone().into(), (i as i32 + 1).into()],
        ))
        .await?;
    }
    Ok(())
}

// ------------------------------------------------------------------ create and update

pub(crate) async fn create_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, req: &WorkOrderNew) -> AppResult<WorkOrderView> {
    writable_zone(db, scope, req.zone_id).await?;
    check_refs(db, req.zone_id, req.activity_type_id, &req.room_ids, &req.assignee_ids).await?;
    if req.estimated_minutes.is_some_and(|m| m < 0) {
        return Err(AppError::bad("The estimate can't be negative."));
    }
    let tasks = tidy(&req.task_labels)?;
    let id: Uuid = db
        .query_one(st(
            "INSERT INTO res_work_orders (origin, lifecycle, zone_id, zone_wide, activity_type_id, scheduled_date, estimated_minutes, notes_sealed, reporter_sealed, entered_by, entered_at, assignee_ids) \
             VALUES ('native', 'Draft', $1, $2, $3, $4, $5, $6, $7, $8, now(), $9) RETURNING id",
            vec![
                req.zone_id.into(), req.zone_wide.into(), req.activity_type_id.into(), req.scheduled_date.into(), req.estimated_minutes.into(),
                seal_text(&req.notes)?.into(), seal_text(&req.reporter)?.into(), actor.into(), json!(req.assignee_ids).into(),
            ],
        ))
        .await?
        .ok_or_else(|| AppError::bad("The work order could not be saved."))?
        .try_get("", "id")?;
    set_rooms(db, id, &req.room_ids).await?;
    set_tasks(db, id, req.activity_type_id, &tasks).await?;
    audit(db, actor, "res_work_orders", id, "create", Value::Null, json!({ "lifecycle": "Draft", "zone_id": req.zone_id }), "").await?;
    view(db, id).await
}

/// Tests: a native order created the real way, for the next phases' tests.
#[cfg(test)]
pub(crate) async fn create_order_for_test(db: &impl ConnectionTrait, actor: Uuid, req: &WorkOrderNew) -> Uuid {
    create_in(db, actor, &Scope { areas: vec![], allowed: None }, req).await.unwrap().id
}

async fn create(State(state): State<AppState>, user: CurrentUser, Json(req): Json<WorkOrderNew>) -> AppResult<Json<WorkOrderView>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let v = create_in(&txn, user.0.id, &scope, &req).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct Locked {
    zone_id: Option<Uuid>,
    origin: String,
    lifecycle: Option<String>,
    version: i32,
    submitted_by: Option<Uuid>,
    verified: bool,
    assignees: i64,
}

async fn lock(db: &impl ConnectionTrait, scope: &Scope, id: Uuid) -> AppResult<Locked> {
    let l: Locked = row(
        db,
        "SELECT jsonb_build_object('zone_id', zone_id, 'origin', origin, 'lifecycle', lifecycle, 'version', version, 'submitted_by', submitted_by, 'verified', verified_at IS NOT NULL, \
         'assignees', jsonb_array_length(assignee_ids)) AS j FROM res_work_orders WHERE id = $1 FOR UPDATE",
        vec![id.into()],
    )
    .await?
    .ok_or_else(|| AppError::not_found("work order"))?;
    require_reach(db, scope, l.zone_id, "work order").await?;
    Ok(l)
}

async fn update_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, req: &WorkOrderPatch) -> AppResult<WorkOrderView> {
    let l = lock(db, scope, id).await?;
    if l.origin != "native" {
        return Err(AppError::bad("Imported work is read-only history."));
    }
    if l.version != req.version {
        return Err(changed("work order"));
    }
    let lifecycle = l.lifecycle.as_deref().and_then(WorkLifecycle::parse).ok_or_else(|| AppError::bad("This work order has no lifecycle."))?;
    if matches!(lifecycle, WorkLifecycle::Verified | WorkLifecycle::Closed) {
        return Err(AppError::bad("Verified and closed work can't be edited."));
    }
    let zone = l.zone_id.ok_or_else(|| AppError::bad("This work order has no zone."))?;
    if req.estimated_minutes.is_some_and(|m| m < 0) {
        return Err(AppError::bad("The estimate can't be negative."));
    }
    let rooms = req.room_ids.clone().unwrap_or_default();
    let people = req.assignee_ids.clone().unwrap_or_default();
    check_refs(db, zone, None, &rooms, &people).await?;
    if let (Some(a), Some(b)) = (req.actual_start, req.actual_end) {
        if b < a {
            return Err(AppError::bad("The work can't end before it starts."));
        }
    }
    db.execute(st(
        "UPDATE res_work_orders SET version = version + 1, scheduled_date = COALESCE($2, scheduled_date), estimated_minutes = COALESCE($3, estimated_minutes), \
         zone_wide = COALESCE($4, zone_wide), assignee_ids = COALESCE($5::jsonb, assignee_ids), notes_sealed = CASE WHEN $6::jsonb IS NULL THEN notes_sealed ELSE $6::jsonb END, \
         reporter_sealed = CASE WHEN $7::jsonb IS NULL THEN reporter_sealed ELSE $7::jsonb END, actual_start = COALESCE($8, actual_start), actual_end = COALESCE($9, actual_end) WHERE id = $1",
        vec![
            id.into(), req.scheduled_date.into(), req.estimated_minutes.into(), req.zone_wide.into(), req.assignee_ids.as_ref().map(|a| json!(a)).into(),
            req.notes.as_deref().map(seal_text).transpose()?.flatten().into(), req.reporter.as_deref().map(seal_text).transpose()?.flatten().into(),
            req.actual_start.into(), req.actual_end.into(),
        ],
    ))
    .await?;
    if req.room_ids.is_some() {
        set_rooms(db, id, &rooms).await?;
    }
    audit(db, actor, "res_work_orders", id, "update", json!({ "version": l.version }), json!({ "version": l.version + 1 }), "").await?;
    view(db, id).await
}

async fn update(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<WorkOrderPatch>) -> AppResult<Json<WorkOrderView>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let v = update_in(&txn, user.0.id, &scope, id, &req).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(v))
}

// ------------------------------------------------------------------ lifecycle

pub(crate) async fn transition_in(db: &impl ConnectionTrait, actor: Uuid, can_verify: bool, scope: &Scope, id: Uuid, req: &TransitionRequest) -> AppResult<WorkOrderView> {
    let l = lock(db, scope, id).await?;
    if l.version != req.version {
        return Err(changed("work order"));
    }
    let reason = req.reason.as_deref().unwrap_or("").trim();
    if l.origin != "native" {
        // Imported history: a person can only confirm it, once.
        check_historical_transition(req.to, can_verify).map_err(AppError::bad)?;
        if l.verified {
            return Err(AppError::Conflict("This imported record is already confirmed.".into()));
        }
        db.execute(st("UPDATE res_work_orders SET verified_by = $2, verified_at = now(), version = version + 1 WHERE id = $1", vec![id.into(), actor.into()])).await?;
        audit(db, actor, "res_work_orders", id, "verify_historical", json!({ "verified": false }), json!({ "verified": true, "reason_sealed": seal_text(reason)? }), "").await?;
        return view(db, id).await;
    }
    let from = l.lifecycle.as_deref().and_then(WorkLifecycle::parse).ok_or_else(|| AppError::bad("This work order has no lifecycle."))?;
    check_transition(from, req.to, reason, actor, l.submitted_by, can_verify).map_err(AppError::bad)?;
    if req.to == WorkLifecycle::Assigned && l.assignees == 0 {
        return Err(AppError::bad("Assign at least one person before the work is assigned."));
    }
    // No bypass: work starts only under a current access permission for this order or its whole zone.
    // (An emergency-entry protocol is an open owner question, O-39; none is built.)
    if req.to == WorkLifecycle::InProgress && !super::residential_access::has_current_access(db, id, l.zone_id, chrono::Utc::now()).await? {
        return Err(AppError::Conflict(shared::residential_assets::NO_PERMISSION.into()));
    }
    let done = db
        .execute(st(
            "UPDATE res_work_orders SET lifecycle = $2::text, version = version + 1, \
             submitted_by = CASE $2::text WHEN 'Submitted' THEN $4::uuid WHEN 'InProgress' THEN NULL ELSE submitted_by END, \
             submitted_at = CASE $2::text WHEN 'Submitted' THEN now() WHEN 'InProgress' THEN NULL ELSE submitted_at END, \
             actual_start = CASE WHEN $2::text IN ('InProgress', 'Submitted') THEN COALESCE(actual_start, now()) ELSE actual_start END, \
             actual_end = CASE $2::text WHEN 'Submitted' THEN COALESCE(actual_end, now()) WHEN 'InProgress' THEN NULL ELSE actual_end END, \
             verified_by = CASE $2::text WHEN 'Verified' THEN $4::uuid ELSE verified_by END, verified_at = CASE $2::text WHEN 'Verified' THEN now() ELSE verified_at END, \
             blocked_reason_sealed = CASE $2::text WHEN 'Blocked' THEN $5::jsonb WHEN 'Planned' THEN NULL WHEN 'Deferred' THEN NULL ELSE blocked_reason_sealed END, \
             deferred_reason_sealed = CASE $2::text WHEN 'Deferred' THEN $5::jsonb WHEN 'Planned' THEN NULL WHEN 'Blocked' THEN NULL ELSE deferred_reason_sealed END \
             WHERE id = $1 AND version = $3",
            vec![id.into(), req.to.key().into(), req.version.into(), actor.into(), seal_text(reason)?.into()],
        ))
        .await?;
    if done.rows_affected() == 0 {
        return Err(changed("work order"));
    }
    // The reason is personal text: it goes into the history sealed.
    audit(db, actor, "res_work_orders", id, "transition", json!({ "lifecycle": from.key() }), json!({ "lifecycle": req.to.key(), "reason_sealed": seal_text(reason)? }), "").await?;
    view(db, id).await
}

async fn transition(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<TransitionRequest>) -> AppResult<Json<WorkOrderView>> {
    // Verifying is the alert handlers' job; every other move is work.
    need_any(&user, &[Permission::WorkResidential, Permission::ManageResidentialAlerts])?;
    if req.to != WorkLifecycle::Verified {
        need(&user, Permission::WorkResidential)?;
    }
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let v = transition_in(&txn, user.0.id, user.0.can(Permission::ManageResidentialAlerts), &scope, id, &req).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(v))
}

pub(crate) async fn task_done_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, task: Uuid) -> AppResult<WorkOrderView> {
    let l = lock(db, scope, id).await?;
    if l.origin != "native" {
        return Err(AppError::bad("Imported work is read-only history."));
    }
    if l.lifecycle.as_deref() != Some(WorkLifecycle::InProgress.key()) {
        return Err(AppError::bad("Tasks are ticked while the work is in progress."));
    }
    // Idempotent: a task already done keeps its first time and person.
    let hit = db
        .execute(st(
            "UPDATE res_work_order_tasks t SET status = 'done', done_at = COALESCE(done_at, now()), done_by = COALESCE(done_by, $3) \
             WHERE t.id = $2 AND t.work_order_id = $1 AND t.origin = 'native'",
            vec![id.into(), task.into(), actor.into()],
        ))
        .await?;
    if hit.rows_affected() == 0 {
        return Err(AppError::not_found("task"));
    }
    audit(db, actor, "res_work_order_tasks", task, "done", Value::Null, json!({ "work_order_id": id }), "").await?;
    view(db, id).await
}

async fn task_done(State(state): State<AppState>, user: CurrentUser, Path((id, task_id)): Path<(Uuid, Uuid)>) -> AppResult<Json<WorkOrderView>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let v = task_done_in(&txn, user.0.id, &scope, id, task_id).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(v))
}

// ------------------------------------------------------------------ plans: convert and reconcile

/// Creates the one native order of a plan (Planned), or returns the one it already has.
async fn convert_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, plan: Uuid) -> AppResult<WorkOrderView> {
    #[derive(Deserialize)]
    struct Plan {
        zone_id: Option<Uuid>,
        zone_wide: bool,
        activity_type_id: Option<Uuid>,
        scheduled_date: Option<chrono::NaiveDate>,
        estimated_minutes: Option<i32>,
        labels: Vec<String>,
        converted: bool,
        done: bool,
    }
    let p: Plan = row(
        db,
        "SELECT jsonb_build_object('zone_id', r.zone_id, 'zone_wide', r.zone_wide, 'activity_type_id', r.activity_type_id, 'scheduled_date', r.scheduled_date, \
         'estimated_minutes', r.estimated_minutes, 'labels', r.task_labels, 'converted', r.converted_at IS NOT NULL, \
         'done', lower(coalesce(r.status, '')) IN ('done', 'completed', 'complete', 'closed')) AS j FROM res_planned_tasks r WHERE r.id = $1 FOR UPDATE",
        vec![plan.into()],
    )
    .await?
    .ok_or_else(|| AppError::not_found("plan"))?;
    require_reach(db, scope, p.zone_id, "plan").await?;
    if p.converted {
        let existing: Option<Uuid> = db.query_one(st("SELECT id FROM res_work_orders WHERE from_plan_id = $1", vec![plan.into()])).await?.map(|r| r.try_get("", "id")).transpose()?;
        return view(db, existing.ok_or_else(|| AppError::Conflict("This plan was converted, but its work order is missing.".into()))?).await;
    }
    if p.done {
        return Err(AppError::bad("A plan that is already done isn't converted."));
    }
    let zone = p.zone_id.ok_or_else(|| AppError::bad("A plan with no zone can't become a work order."))?;
    writable_zone(db, scope, zone).await?;
    let id: Uuid = db
        .query_one(st(
            "INSERT INTO res_work_orders (origin, lifecycle, zone_id, zone_wide, activity_type_id, scheduled_date, estimated_minutes, entered_by, entered_at, from_plan_id) \
             VALUES ('native', 'Planned', $1, $2, $3, $4, $5, $6, now(), $7) RETURNING id",
            vec![zone.into(), p.zone_wide.into(), p.activity_type_id.into(), p.scheduled_date.into(), p.estimated_minutes.into(), actor.into(), plan.into()],
        ))
        .await?
        .ok_or_else(|| AppError::bad("The work order could not be saved."))?
        .try_get("", "id")?;
    db.execute(st(
        "INSERT INTO res_work_order_rooms (work_order_id, ordinal, room_id, room_raw_sealed) SELECT $1::uuid, ordinal, room_id, room_raw_sealed FROM res_planned_task_rooms WHERE planned_task_id = $2",
        vec![id.into(), plan.into()],
    ))
    .await?;
    set_tasks(db, id, p.activity_type_id, &tidy(&p.labels)?).await?;
    db.execute(st("UPDATE res_planned_tasks SET converted_at = now() WHERE id = $1", vec![plan.into()])).await?;
    audit(db, actor, "res_planned_tasks", plan, "convert", Value::Null, json!({ "work_order_id": id }), "").await?;
    view(db, id).await
}

async fn convert(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<WorkOrderView>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let v = convert_in(&txn, user.0.id, &scope, id).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct Side {
    id: Uuid,
    zone_id: Uuid,
    activity: Uuid,
    date: chrono::NaiveDate,
    rooms: Vec<Uuid>,
    labels: Vec<String>,
}

fn overlap<T: std::hash::Hash + Eq>(a: &[T], b: &[T]) -> usize {
    let set: HashSet<&T> = a.iter().collect();
    b.iter().collect::<HashSet<_>>().into_iter().filter(|x| set.contains(*x)).count()
}

fn norm(labels: &[String]) -> Vec<String> {
    labels.iter().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty()).collect()
}

/// Computes the candidates for plans in reach; decided matches (Confirmed or Rejected) are never touched.
async fn reconcile_in(db: &impl ConnectionTrait, scope: &Scope) -> AppResult<ReconcileResult> {
    let plans: Vec<Side> = rows(
        db,
        &format!(
            "SELECT jsonb_build_object('id', r.id, 'zone_id', r.zone_id, 'activity', r.activity_type_id, 'date', r.scheduled_date, \
             'rooms', COALESCE((SELECT jsonb_agg(pr.room_id) FROM res_planned_task_rooms pr WHERE pr.planned_task_id = r.id AND pr.room_id IS NOT NULL), '[]'::jsonb), \
             'labels', r.task_labels) AS j FROM res_planned_tasks r LEFT JOIN res_zones z ON z.id = r.zone_id \
             WHERE {VISIBLE} AND r.zone_id IS NOT NULL AND r.activity_type_id IS NOT NULL AND r.scheduled_date IS NOT NULL AND {PLAN_UNRESOLVED}"
        ),
        vec![scope.sql()],
    )
    .await?;
    let orders: Vec<Side> = rows(
        db,
        &format!(
            "SELECT jsonb_build_object('id', r.id, 'zone_id', r.zone_id, 'activity', r.activity_type_id, 'date', r.scheduled_date, \
             'rooms', COALESCE((SELECT jsonb_agg(w.room_id) FROM res_work_order_rooms w WHERE w.work_order_id = r.id AND w.room_id IS NOT NULL), '[]'::jsonb), \
             'labels', COALESCE((SELECT jsonb_agg(t.label) FROM res_work_order_tasks t WHERE t.work_order_id = r.id AND t.label IS NOT NULL), '[]'::jsonb)) AS j \
             FROM res_work_orders r LEFT JOIN res_zones z ON z.id = r.zone_id \
             WHERE {VISIBLE} AND r.zone_id IS NOT NULL AND r.activity_type_id IS NOT NULL AND r.scheduled_date IS NOT NULL AND r.from_plan_id IS NULL \
             AND (r.import_status = 'historical_completed' OR r.lifecycle IN ('Submitted', 'Verified', 'Closed'))"
        ),
        vec![scope.sql()],
    )
    .await?;
    let mut by_key: HashMap<(Uuid, Uuid), Vec<&Side>> = HashMap::new();
    for o in &orders {
        by_key.entry((o.zone_id, o.activity)).or_default().push(o);
    }
    let mut added = 0;
    for p in &plans {
        for o in by_key.get(&(p.zone_id, p.activity)).into_iter().flatten() {
            let Some((score, reasons)) = plan_match((o.date - p.date).num_days(), overlap(&p.rooms, &o.rooms), overlap(&norm(&p.labels), &norm(&o.labels))) else { continue };
            let fresh = db
                .query_one(st(
                    "INSERT INTO res_plan_matches (plan_id, work_order_id, score, reasons) VALUES ($1, $2, $3, $4) \
                     ON CONFLICT (plan_id, work_order_id) DO UPDATE SET score = EXCLUDED.score, reasons = EXCLUDED.reasons WHERE res_plan_matches.status = 'Candidate' \
                     RETURNING (xmax = 0) AS fresh",
                    vec![p.id.into(), o.id.into(), score.into(), json!(reasons).into()],
                ))
                .await?;
            if let Some(r) = fresh {
                added += i64::from(r.try_get::<bool>("", "fresh")?);
            }
        }
    }
    let candidates = super::count(
        db,
        &format!("SELECT count(*) AS n FROM res_plan_matches m JOIN res_planned_tasks r ON r.id = m.plan_id LEFT JOIN res_zones z ON z.id = r.zone_id WHERE m.status = 'Candidate' AND {VISIBLE}"),
        vec![scope.sql()],
    )
    .await?;
    Ok(ReconcileResult { candidates, added })
}

async fn reconcile(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<ReconcileResult>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let out = reconcile_in(&txn, &scope).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[derive(Deserialize, Default)]
struct MatchQuery {
    status: Option<String>,
}

async fn matches(State(state): State<AppState>, user: CurrentUser, Query(q): Query<MatchQuery>) -> AppResult<Json<Vec<PlanMatchRow>>> {
    need(&user, Permission::ViewResidential)?;
    let filter = match q.status.as_deref().filter(|s| !s.is_empty()) {
        None => String::new(),
        Some(s @ ("Candidate" | "Confirmed" | "Rejected")) => format!(" AND m.status = '{s}'"),
        Some(_) => return Err(AppError::bad("status must be Candidate, Confirmed or Rejected.")),
    };
    let scope = Scope::load(&state.db, &user).await?;
    Ok(Json(
        rows(
            &state.db,
            &format!(
                "SELECT jsonb_build_object('id', m.id, 'plan_id', m.plan_id, 'work_order_id', m.work_order_id, 'score', m.score, 'reasons', m.reasons, 'status', m.status, \
                 'zone_id', z.id, 'zone_name', z.name, 'plan_date', r.scheduled_date, 'order_date', o.scheduled_date) AS j \
                 FROM res_plan_matches m JOIN res_planned_tasks r ON r.id = m.plan_id JOIN res_work_orders o ON o.id = m.work_order_id LEFT JOIN res_zones z ON z.id = r.zone_id \
                 WHERE {VISIBLE}{filter} ORDER BY m.status, m.score DESC, m.id LIMIT 500"
            ),
            vec![scope.sql()],
        )
        .await?,
    ))
}

async fn decide_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, req: &DecideRequest) -> AppResult<()> {
    let reason = req.reason.trim();
    if reason.is_empty() {
        return Err(AppError::bad("Say why (it stays in the history)."));
    }
    let m: Option<Value> = row(
        db,
        "SELECT jsonb_build_object('status', m.status, 'zone_id', r.zone_id, 'plan_id', m.plan_id) AS j FROM res_plan_matches m JOIN res_planned_tasks r ON r.id = m.plan_id WHERE m.id = $1 FOR UPDATE OF m",
        vec![id.into()],
    )
    .await?;
    let m = m.ok_or_else(|| AppError::not_found("match"))?;
    let zone: Option<Uuid> = serde_json::from_value(m["zone_id"].clone()).ok().flatten();
    if !in_reach(db, scope, zone).await? {
        return Err(AppError::not_found("match"));
    }
    if m["status"] != "Candidate" {
        return Err(AppError::Conflict("This match was already decided.".into()));
    }
    let status = if req.confirm { "Confirmed" } else { "Rejected" };
    db.execute(st(
        "UPDATE res_plan_matches SET status = $2, decided_by = $3, decided_at = now(), decision_reason_sealed = $4 WHERE id = $1",
        vec![id.into(), status.into(), actor.into(), seal_text(reason)?.into()],
    ))
    .await?;
    audit(db, actor, "res_plan_matches", id, "decide", json!({ "status": "Candidate" }), json!({ "status": status, "plan_id": m["plan_id"], "reason_sealed": seal_text(reason)? }), "").await
}

async fn decide(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<DecideRequest>) -> AppResult<Json<Value>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    decide_in(&txn, user.0.id, &scope, id, &req).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use sea_orm::DatabaseTransaction;
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::services::residential_import::{import_in, Options};

    const FIXTURE: &str = include_str!("../../../tests/fixtures/residential_synthetic.json");

    #[test]
    fn overlaps_count_each_shared_item_once_and_labels_ignore_case_and_blanks() {
        let a = Uuid::from_u128(1);
        let b = Uuid::from_u128(2);
        assert_eq!(overlap(&[a, b], &[b, b, Uuid::from_u128(3)]), 1);
        assert_eq!(overlap::<Uuid>(&[], &[a]), 0);
        assert_eq!(norm(&["  Check Filter ".into(), "".into()]), vec!["check filter".to_string()]);
        assert_eq!(overlap(&norm(&["Check filter".into()]), &norm(&["CHECK FILTER ".into(), "wipe".into()])), 1);
        assert!(tidy(&vec!["a".to_string(); 61]).is_err() && tidy(&["x".repeat(201)]).is_err());
        assert_eq!(tidy(&[" a ".into(), " ".into()]).unwrap(), vec!["a".to_string()]);
    }

    #[test]
    fn the_work_view_reads_its_own_tables_and_never_the_sealed_notes() {
        let sql = view_sql();
        assert!(sql.contains("res_work_order_tasks") && !sql.contains("notes_sealed") && !sql.contains("reporter_sealed") && sql.contains(TASK_DONE));
        assert!(TASK_DONE.starts_with("lower(coalesce(t.status"));
    }

    // ---- database tests (skip without SITEMONITOR_TEST_DATABASE_URL); each runs in a transaction that is rolled back ----

    async fn fixture(db: &sea_orm::DatabaseConnection) -> DatabaseTransaction {
        let txn = db.begin().await.unwrap();
        let all: Vec<&str> = crate::tables::ALL.iter().map(|(t, _)| *t).filter(|t| t.starts_with("res_") || *t == "fin_replacement_links").collect();
        crate::testdb::estate_lock(&txn).await;
        txn.execute_unprepared(&format!("TRUNCATE {}", all.join(", "))).await.unwrap();
        let sha = format!("{:x}", Sha256::digest(FIXTURE.as_bytes()));
        import_in(&txn, FIXTURE.as_bytes(), "synthetic.json", &Options { commit: true, approved_sha256: Some(sha) }).await.unwrap();
        txn
    }

    fn office() -> Scope {
        Scope { areas: vec![], allowed: None }
    }

    async fn id_of(txn: &DatabaseTransaction, sql: &str) -> Uuid {
        txn.query_one(st(sql, vec![])).await.unwrap().expect(sql).try_get("", "id").unwrap()
    }

    /// A real account to act as (`entered_by` and friends reference users); the e2e database always has some.
    async fn people(txn: &DatabaseTransaction) -> Option<(Uuid, Uuid)> {
        let ids: Vec<Uuid> = txn.query_all(st("SELECT id FROM users WHERE is_active ORDER BY username LIMIT 2", vec![])).await.unwrap().iter().map(|r| r.try_get("", "id").unwrap()).collect();
        (ids.len() == 2).then(|| (ids[0], ids[1]))
    }

    #[tokio::test]
    async fn converting_a_plan_twice_gives_the_same_order_and_the_plan_is_kept() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let Some((a, _)) = people(&txn).await else { return txn.rollback().await.unwrap() };
        let plan = id_of(&txn, "SELECT id FROM res_planned_tasks WHERE source_id = 'pl1'").await;
        let first = convert_in(&txn, a, &office(), plan).await.unwrap();
        let second = convert_in(&txn, a, &office(), plan).await.unwrap();
        assert_eq!(first.id, second.id, "a second call returns the same order");
        assert_eq!((first.lifecycle.as_deref(), first.origin.as_str(), first.from_plan_id), (Some("Planned"), "native", Some(plan)));
        assert_eq!(super::super::count(&txn, "SELECT count(*) AS n FROM res_work_orders WHERE from_plan_id IS NOT NULL", vec![]).await.unwrap(), 1);
        assert_eq!(super::super::count(&txn, "SELECT count(*) AS n FROM res_planned_tasks WHERE source_id = 'pl1' AND converted_at IS NOT NULL", vec![]).await.unwrap(), 1, "the plan is kept and stamped");
        assert!(!first.room_ids.is_empty(), "the plan's rooms are copied");
        assert!(!first.tasks.is_empty() && first.tasks.windows(2).all(|w| w[0].sort_order < w[1].sort_order), "the checklist keeps its order");
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn reconciliation_proposes_candidates_and_never_links_without_a_decision() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let Some((a, _)) = people(&txn).await else { return txn.rollback().await.unwrap() };
        // A plan on the same zone and activity as the completed order w1, a few days from its date, sharing its room and task label.
        let (z1, act, room) = (
            id_of(&txn, "SELECT id FROM res_zones WHERE source_id = 'z1'").await,
            id_of(&txn, "SELECT activity_type_id AS id FROM res_work_orders WHERE source_id = 'w1'").await,
            id_of(&txn, "SELECT room_id AS id FROM res_work_order_rooms WHERE work_order_id = (SELECT id FROM res_work_orders WHERE source_id = 'w1') LIMIT 1").await,
        );
        let plan = id_of(
            &txn,
            &format!(
                "INSERT INTO res_planned_tasks (source_id, zone_id, activity_type_id, status, scheduled_date, task_labels) VALUES ('p-match', '{z1}', '{act}', 'open', DATE '2026-11-03', '[\"check filter\"]') RETURNING id"
            ),
        )
        .await;
        txn.execute(st("INSERT INTO res_planned_task_rooms (planned_task_id, ordinal, room_id, room_raw_sealed) VALUES ($1, 0, $2, to_jsonb('R'::text))", vec![plan.into(), room.into()])).await.unwrap();
        let out = reconcile_in(&txn, &office()).await.unwrap();
        assert!(out.added >= 1 && out.candidates >= 1);
        let m: Value = row(&txn, "SELECT to_jsonb(m) AS j FROM res_plan_matches m WHERE plan_id = $1", vec![plan.into()]).await.unwrap().expect("a candidate");
        assert_eq!(m["status"], "Candidate");
        assert!(m["score"].as_i64().unwrap() >= 60);
        let linked = |sql: &'static str| super::super::count(&txn, sql, vec![]);
        assert_eq!(linked("SELECT count(*) AS n FROM res_work_orders WHERE from_plan_id IS NOT NULL").await.unwrap(), 0, "nothing is linked");
        assert_eq!(linked("SELECT count(*) AS n FROM res_planned_tasks WHERE converted_at IS NOT NULL").await.unwrap(), 0);
        assert_eq!(linked("SELECT count(*) AS n FROM res_plan_matches WHERE status <> 'Candidate'").await.unwrap(), 0);
        // Running it again adds nothing new.
        assert_eq!(reconcile_in(&txn, &office()).await.unwrap().added, 0);
        // A decision needs a reason and is final.
        let mid: Uuid = serde_json::from_value(m["id"].clone()).unwrap();
        assert!(decide_in(&txn, a, &office(), mid, &DecideRequest { confirm: true, reason: " ".into() }).await.is_err());
        decide_in(&txn, a, &office(), mid, &DecideRequest { confirm: false, reason: "Different work".into() }).await.unwrap();
        assert!(decide_in(&txn, a, &office(), mid, &DecideRequest { confirm: true, reason: "x".into() }).await.is_err(), "already decided");
        assert_eq!(reconcile_in(&txn, &office()).await.unwrap().added, 0, "a rejected match is not proposed again");
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn the_work_lifecycle_versions_and_the_verifier_rules_hold_in_the_database() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let Some((a, b)) = people(&txn).await else { return txn.rollback().await.unwrap() };
        let scope = office();
        let z1 = id_of(&txn, "SELECT id FROM res_zones WHERE source_id = 'z1'").await;
        let worker = id_of(&txn, "INSERT INTO res_people (kind, source_key, name_sealed, active) VALUES ('Technician', 'test-tech', to_jsonb('x'::text), true) RETURNING id").await;
        let new = WorkOrderNew { zone_id: z1, activity_type_id: None, scheduled_date: None, estimated_minutes: Some(30), zone_wide: false, room_ids: vec![], task_labels: vec!["One".into(), "Two".into()], assignee_ids: vec![worker], notes: "Synthetic".into(), reporter: "Kiosk".into() };
        let o = create_in(&txn, a, &scope, &new).await.unwrap();
        assert_eq!((o.lifecycle.as_deref(), o.version, o.tasks.len()), (Some("Draft"), 1, 2));
        let go = |to, version, reason: &str, who, verify| {
            let req = TransitionRequest { to, reason: Some(reason.into()), version };
            let (scope, txn) = (&scope, &txn);
            async move { transition_in(txn, who, verify, scope, o.id, &req).await }
        };
        let o = go(WorkLifecycle::Planned, 1, "", a, false).await.unwrap();
        // A stale version answers 409.
        assert!(matches!(go(WorkLifecycle::Assigned, 1, "", a, false).await, Err(AppError::Conflict(_))));
        assert!(matches!(update_in(&txn, a, &scope, o.id, &WorkOrderPatch { version: 1, ..Default::default() }).await, Err(AppError::Conflict(_))));
        let o = update_in(&txn, a, &scope, o.id, &WorkOrderPatch { version: o.version, estimated_minutes: Some(45), ..Default::default() }).await.unwrap();
        assert_eq!(o.estimated_minutes, Some(45));
        let o = go(WorkLifecycle::Assigned, o.version, "", a, false).await.unwrap();
        // Ticking a task needs the work to be in progress.
        assert!(task_done_in(&txn, a, &scope, o.id, o.tasks[0].id).await.is_err());
        // Phase 12A: no current access permission, no start (and no bypass); a zone-wide approval, recorded the real way, opens it.
        assert!(matches!(go(WorkLifecycle::InProgress, o.version, "", a, false).await, Err(AppError::Conflict(m)) if m == "No current access permission for this work"));
        super::super::residential_access::grant_zone_in(&txn, a, z1, chrono::Utc::now()).await;
        let o = go(WorkLifecycle::InProgress, o.version, "", a, false).await.unwrap();
        assert!(o.actual_start.is_some() && o.actual_end.is_none());
        let o = task_done_in(&txn, a, &scope, o.id, o.tasks[0].id).await.unwrap();
        assert!(o.tasks[0].done && !o.tasks[1].done);
        let o = go(WorkLifecycle::Submitted, o.version, "", a, false).await.unwrap();
        // QA rejection needs a reason and returns to InProgress.
        assert!(go(WorkLifecycle::InProgress, o.version, "", b, true).await.is_err());
        let o = go(WorkLifecycle::InProgress, o.version, "Redo the second task", b, true).await.unwrap();
        let o = go(WorkLifecycle::Submitted, o.version, "", a, false).await.unwrap();
        // The submitter can't verify; without the right nobody can; a different person with the right can.
        assert!(go(WorkLifecycle::Verified, o.version, "", a, true).await.is_err());
        assert!(go(WorkLifecycle::Verified, o.version, "", b, false).await.is_err());
        let o = go(WorkLifecycle::Verified, o.version, "", b, true).await.unwrap();
        assert!(o.verified);
        // Every move left an audit row, and the reason is sealed there.
        assert!(super::super::count(&txn, &format!("SELECT count(*) AS n FROM res_audit_events WHERE entity_id = '{}' AND action = 'transition'", o.id), vec![]).await.unwrap() >= 6);
        assert_eq!(super::super::count(&txn, "SELECT count(*) AS n FROM res_audit_events WHERE after::text LIKE '%Redo the second task%'", vec![]).await.unwrap(), 0, "reasons never sit in the history as plain text");
        // Imported rows are read-only history: only a confirmation, once, by someone with the right.
        let old = id_of(&txn, "SELECT id FROM res_work_orders WHERE source_id = 'w1'").await;
        let hist = |to, who_can: bool, version| {
            let req = TransitionRequest { to, reason: None, version };
            let (scope, txn) = (&scope, &txn);
            async move { transition_in(txn, b, who_can, scope, old, &req).await }
        };
        assert!(hist(WorkLifecycle::Closed, true, 1).await.is_err());
        assert!(hist(WorkLifecycle::Verified, false, 1).await.is_err());
        assert!(update_in(&txn, a, &scope, old, &WorkOrderPatch { version: 1, ..Default::default() }).await.is_err(), "imported work can't be edited");
        assert!(hist(WorkLifecycle::Verified, true, 1).await.unwrap().verified);
        assert!(hist(WorkLifecycle::Verified, true, 2).await.is_err(), "already confirmed");
        txn.rollback().await.unwrap();
    }
}
