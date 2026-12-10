//! `/api/construction/*` schedule and controls (Phase 30 / B5): calendars and holidays, activity dates and
//! links, baselines and variations, inspections and deficiencies, crew and equipment, and schedule alerts.
//! Every write checks its permission, then the project's workspace, zone and team, runs in one transaction
//! with its audit row, and answers with the refreshed schedule. "Someone else" rules are also DB CHECKs.

use axum::extract::{Path, State};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use chrono::{NaiveDate, Utc};
use sea_orm::{ConnectionTrait, DatabaseTransaction, EntityTrait, TransactionTrait};
use serde_json::json;
use shared::construction::ProjectRole;
use shared::schedule::*;
use shared::ws::DataScope;
use shared::Permission;
use uuid::Uuid;

use crate::convert::{enc, try_dec, unreadable};
use crate::entities::{prelude::WorkItems, work_item};
use crate::error::{AppError, AppResult};
use crate::services::construction::{self as svc, st};
use crate::services::construction_daily::today;
use crate::services::schedule as sched;
use crate::state::{AppState, CurrentUser};

const SCOPE: &[DataScope] = &[DataScope::Construction];
const STALE: &str = "This was changed by someone else. Reload it and try again.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/construction/projects/{id}/schedule", get(schedule))
        .route("/construction/projects/{id}/resources", get(resources))
        .route("/construction/projects/{id}/calendar", put(save_calendar))
        .route("/construction/projects/{id}/holidays", post(add_holiday))
        .route("/construction/holidays/{id}", delete(remove_holiday))
        .route("/construction/activities/{id}/dates", put(activity_dates))
        .route("/construction/projects/{id}/dependencies", post(add_dependency))
        .route("/construction/dependencies/{id}", delete(remove_dependency))
        .route("/construction/projects/{id}/baseline", post(capture_baseline))
        .route("/construction/projects/{id}/variations", post(request_variation))
        .route("/construction/variations/{id}/decide", post(decide_variation))
        .route("/construction/projects/{id}/inspections", post(request_inspection))
        .route("/construction/inspections/{id}/decide", post(decide_inspection))
        .route("/construction/projects/{id}/deficiencies", post(raise_deficiency))
        .route("/construction/deficiencies/{id}/fix", post(fix_deficiency))
        .route("/construction/deficiencies/{id}/verify", post(verify_deficiency))
        .route("/construction/deficiencies/{id}/reopen", post(reopen_deficiency))
        .route("/construction/projects/{id}/assignments", post(assign_crew))
        .route("/construction/assignments/{id}", delete(unassign_crew))
        .route("/construction/projects/{id}/bookings", post(book_equipment))
        .route("/construction/bookings/{id}", delete(cancel_booking))
        .route("/construction/alerts/{id}/acknowledge", post(acknowledge_alert))
        .route("/construction/alerts/{id}/resolve", post(resolve_alert))
}

/// The project, checked for `need` on its team and locked for this transaction.
async fn project(txn: &DatabaseTransaction, user: &CurrentUser, id: Uuid, need: ProjectRole) -> AppResult<work_item::Model> {
    let item = svc::require_project(txn, user, id, need).await?;
    txn.execute(st("SELECT 1 FROM work_items WHERE id = $1 FOR UPDATE", vec![id.into()])).await?;
    Ok(item)
}

/// The project a row of `table` belongs to, with the row locked. `table` is always a constant here.
async fn owner(txn: &DatabaseTransaction, table: &str, id: Uuid) -> AppResult<Uuid> {
    let r = txn
        .query_one(st(&format!("SELECT work_item_id FROM {table} WHERE id = $1 FOR UPDATE"), vec![id.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("record"))?;
    Ok(r.try_get("", "work_item_id")?)
}

async fn activity_in(txn: &DatabaseTransaction, work_item_id: Uuid, activity_id: Uuid) -> AppResult<String> {
    let r = txn
        .query_one(st("SELECT code FROM cp_activities WHERE id = $1 AND work_item_id = $2 AND archived_at IS NULL", vec![activity_id.into(), work_item_id.into()]))
        .await?
        .ok_or_else(|| AppError::bad("That activity isn't part of this project."))?;
    Ok(r.try_get("", "code")?)
}

fn trimmed(s: &str, what: &str, max: usize) -> AppResult<String> {
    let t = s.trim();
    if t.is_empty() {
        return Err(AppError::bad(format!("Write the {what}.")));
    }
    if t.chars().count() > max {
        return Err(AppError::bad(format!("The {what} is longer than {max} characters.")));
    }
    Ok(t.to_string())
}

/// Commits, tells the other devices, and answers with the schedule as it is now.
async fn done(state: &AppState, txn: DatabaseTransaction, id: Uuid) -> AppResult<Json<ProjectSchedule>> {
    txn.commit().await?;
    state.hub.changed(SCOPE).await;
    let item = WorkItems::find_by_id(id).one(&state.db).await?.ok_or_else(|| AppError::not_found("project"))?;
    Ok(Json(sched::load(&state.db, &item, Utc::now()).await?))
}

/// `GET /api/construction/projects/{id}/schedule`
async fn schedule(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<ProjectSchedule>> {
    let item = svc::require_project(&state.db, &user, id, ProjectRole::Viewer).await?;
    Ok(Json(sched::load(&state.db, &item, Utc::now()).await?))
}

/// `GET /api/construction/projects/{id}/resources`: active workers' and equipment names for the pickers.
async fn resources(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<ScheduleResources>> {
    user.require(Permission::ManageConstructionSchedule)?;
    svc::require_project(&state.db, &user, id, ProjectRole::Manager).await?;
    let mut workers: Vec<Named> = sched::worker_names(&state.db).await?.into_iter().filter(|(_, (_, archived))| !archived).map(|(id, (name, _))| Named { id, name }).collect();
    workers.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    let assets = state
        .db
        .query_all(st("SELECT id, name FROM assets ORDER BY lower(name)", vec![]))
        .await?
        .iter()
        .map(|r| Ok(Named { id: r.try_get("", "id")?, name: r.try_get("", "name")? }))
        .collect::<AppResult<Vec<_>>>()?;
    Ok(Json(ScheduleResources { workers, assets }))
}

/// `PUT /api/construction/projects/{id}/calendar`
async fn save_calendar(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<SaveCalendarRequest>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::ManageConstructionSchedule)?;
    WorkCalendar::new(req.weekdays, []).map_err(sched::bad)?;
    let txn = state.db.begin().await?;
    project(&txn, &user, id, ProjectRole::Manager).await?;
    let current: i32 = txn
        .query_one(st("SELECT version FROM cp_calendars WHERE work_item_id = $1 FOR UPDATE", vec![id.into()]))
        .await?
        .map(|r| r.try_get("", "version"))
        .transpose()?
        .unwrap_or(0);
    if current != req.version {
        return Err(AppError::Conflict(STALE.into()));
    }
    txn.execute(st(
        "INSERT INTO cp_calendars (work_item_id, weekdays, updated_by) VALUES ($1, $2, $3)
         ON CONFLICT (work_item_id) DO UPDATE SET weekdays = EXCLUDED.weekdays, updated_by = EXCLUDED.updated_by",
        vec![id.into(), req.weekdays.into(), user.0.id.into()],
    ))
    .await?;
    let days: Vec<&str> = (0..7).filter(|i| req.weekdays & (1 << i) != 0).map(|i| WEEKDAY_NAMES[i]).collect();
    svc::audit(&txn, user.0.id, Some(id), "calendar", Some(id), "saved", format!("Working days: {}", days.join(", ")), "", None, Some(json!({ "weekdays": req.weekdays }))).await?;
    done(&state, txn, id).await
}

/// `POST /api/construction/projects/{id}/holidays`: a holiday for this project, or estate-wide (people who
/// manage projects only).
async fn add_holiday(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<AddHolidayRequest>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::ManageConstructionSchedule)?;
    if req.estate_wide {
        user.require(Permission::ManageProjects)?;
    }
    let name = trimmed(&req.name, "holiday's name", 120)?;
    let txn = state.db.begin().await?;
    project(&txn, &user, id, ProjectRole::Manager).await?;
    let taken = txn
        .query_one(st("SELECT 1 AS x FROM cp_holidays WHERE day = $1 AND (work_item_id IS NULL OR work_item_id = $2)", vec![req.day.into(), id.into()]))
        .await?
        .is_some();
    if taken {
        return Err(AppError::bad(format!("{} is already a holiday.", req.day)));
    }
    let scope: Option<Uuid> = (!req.estate_wide).then_some(id);
    txn.execute(st("INSERT INTO cp_holidays (work_item_id, day, name, created_by) VALUES ($1, $2, $3, $4)", vec![scope.into(), req.day.into(), name.clone().into(), user.0.id.into()])).await?;
    svc::audit(&txn, user.0.id, Some(id), "holiday", None, "added", format!("Holiday {} ({name}){}", req.day, if req.estate_wide { ", estate-wide" } else { "" }), "", None, None).await?;
    done(&state, txn, id).await
}

/// `DELETE /api/construction/holidays/{id}`: a project's own holiday (estate-wide ones need ManageProjects
/// and are removed through any project the remover manages: `?` the project they were viewing).
async fn remove_holiday(State(state): State<AppState>, user: CurrentUser, Path(hid): Path<Uuid>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::ManageConstructionSchedule)?;
    let txn = state.db.begin().await?;
    let r = txn.query_one(st("SELECT work_item_id, day FROM cp_holidays WHERE id = $1 FOR UPDATE", vec![hid.into()])).await?.ok_or_else(|| AppError::not_found("holiday"))?;
    let scope: Option<Uuid> = r.try_get("", "work_item_id")?;
    let Some(id) = scope else {
        return Err(AppError::bad("This is an estate-wide holiday; it can't be removed from one project."));
    };
    project(&txn, &user, id, ProjectRole::Manager).await?;
    txn.execute(st("DELETE FROM cp_holidays WHERE id = $1", vec![hid.into()])).await?;
    let day: NaiveDate = r.try_get("", "day")?;
    svc::audit(&txn, user.0.id, Some(id), "holiday", Some(hid), "removed", format!("Holiday {day} removed"), "", None, None).await?;
    done(&state, txn, id).await
}

/// `PUT /api/construction/activities/{id}/dates`: duration, earliest start and waiting time (its version).
async fn activity_dates(State(state): State<AppState>, user: CurrentUser, Path(aid): Path<Uuid>, Json(req): Json<ActivityDatesRequest>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::ManageConstructionSchedule)?;
    check_dates(&req).map_err(AppError::bad)?;
    let txn = state.db.begin().await?;
    let id = owner(&txn, "cp_activities", aid).await?;
    project(&txn, &user, id, ProjectRole::Manager).await?;
    let r = txn
        .query_one(st("SELECT code, version, duration_days, planned_start, wait_days, archived_at IS NOT NULL AS archived FROM cp_activities WHERE id = $1", vec![aid.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("activity"))?;
    if r.try_get::<bool>("", "archived")? {
        return Err(AppError::bad("This activity is archived."));
    }
    if r.try_get::<i32>("", "version")? != req.version {
        return Err(AppError::Conflict(STALE.into()));
    }
    let before = json!({
        "duration_days": r.try_get::<Option<i32>>("", "duration_days")?,
        "planned_start": r.try_get::<Option<NaiveDate>>("", "planned_start")?,
        "wait_days": r.try_get::<i32>("", "wait_days")?,
    });
    txn.execute(st(
        "UPDATE cp_activities SET duration_days = $2, planned_start = $3, wait_days = $4 WHERE id = $1",
        vec![aid.into(), req.duration_days.into(), req.planned_start.into(), req.wait_days.into()],
    ))
    .await?;
    let code: String = r.try_get("", "code")?;
    let after = json!({ "duration_days": req.duration_days, "planned_start": req.planned_start, "wait_days": req.wait_days });
    svc::audit(&txn, user.0.id, Some(id), "activity", Some(aid), "dates", format!("Dates of {code} changed"), "", Some(before), Some(after)).await?;
    done(&state, txn, id).await
}

/// `POST /api/construction/projects/{id}/dependencies`: refused when it would close a loop.
async fn add_dependency(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<AddDependencyRequest>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::ManageConstructionSchedule)?;
    if !(-MAX_LAG..=MAX_LAG).contains(&req.lag_days) {
        return Err(AppError::bad(format!("A lag is {} to {MAX_LAG} working days.", -MAX_LAG)));
    }
    let txn = state.db.begin().await?;
    project(&txn, &user, id, ProjectRole::Manager).await?;
    let pred = activity_in(&txn, id, req.pred_id).await?;
    let succ = activity_in(&txn, id, req.succ_id).await?;
    if sched::would_loop(&txn, id, req.pred_id, req.succ_id).await? {
        return Err(sched::bad(ScheduleError::Cycle));
    }
    let made = txn
        .execute(st(
            "INSERT INTO cp_dependencies (work_item_id, pred_id, succ_id, lag_days, created_by) VALUES ($1, $2, $3, $4, $5) ON CONFLICT (pred_id, succ_id) DO NOTHING",
            vec![id.into(), req.pred_id.into(), req.succ_id.into(), req.lag_days.into(), user.0.id.into()],
        ))
        .await?
        .rows_affected();
    if made == 0 {
        return Err(AppError::bad(format!("{succ} already waits for {pred}.")));
    }
    svc::audit(&txn, user.0.id, Some(id), "dependency", None, "added", format!("{succ} waits for {pred} (lag {})", req.lag_days), "", None, None).await?;
    done(&state, txn, id).await
}

/// `DELETE /api/construction/dependencies/{id}`
async fn remove_dependency(State(state): State<AppState>, user: CurrentUser, Path(did): Path<Uuid>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::ManageConstructionSchedule)?;
    let txn = state.db.begin().await?;
    let id = owner(&txn, "cp_dependencies", did).await?;
    project(&txn, &user, id, ProjectRole::Manager).await?;
    txn.execute(st("DELETE FROM cp_dependencies WHERE id = $1", vec![did.into()])).await?;
    svc::audit(&txn, user.0.id, Some(id), "dependency", Some(did), "removed", "A link between activities was removed".into(), "", None, None).await?;
    done(&state, txn, id).await
}

/// `POST /api/construction/projects/{id}/baseline`: the Original baseline, once. Later ones come only from
/// approved variations.
async fn capture_baseline(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::ManageConstructionSchedule)?;
    let txn = state.db.begin().await?;
    let item = project(&txn, &user, id, ProjectRole::Manager).await?;
    if txn.query_one(st("SELECT 1 AS x FROM cp_baselines WHERE work_item_id = $1", vec![id.into()])).await?.is_some() {
        return Err(AppError::bad("This project already has a baseline. A new one comes from an approved variation."));
    }
    let bid = sched::capture_baseline(&txn, &item, user.0.id, None, today(Utc::now())).await?;
    svc::audit(&txn, user.0.id, Some(id), "baseline", Some(bid), "captured", "Original baseline captured".into(), "", None, None).await?;
    done(&state, txn, id).await
}

/// `POST /api/construction/projects/{id}/variations`: a request to change the baselined plan.
async fn request_variation(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<RequestVariation>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::ManageConstructionSchedule)?;
    let title = trimmed(&req.title, "title", 200)?;
    let reason = trimmed(&req.reason, "reason", 2000)?;
    if req.changes.len() > 200 {
        return Err(AppError::bad("A variation changes at most 200 activities."));
    }
    let txn = state.db.begin().await?;
    project(&txn, &user, id, ProjectRole::Manager).await?;
    if txn.query_one(st("SELECT 1 AS x FROM cp_baselines WHERE work_item_id = $1", vec![id.into()])).await?.is_none() {
        return Err(AppError::bad("Capture the baseline first; a variation revises it."));
    }
    for c in &req.changes {
        activity_in(&txn, id, c.activity_id).await?;
        check_dates(&ActivityDatesRequest { duration_days: c.duration_days, planned_start: None, wait_days: 0, version: 0 }).map_err(AppError::bad)?;
    }
    let r = txn
        .query_one(st(
            "INSERT INTO cp_variations (work_item_id, title, reason, changes, requested_by) VALUES ($1, $2, $3, $4, $5) RETURNING id",
            vec![id.into(), title.clone().into(), reason.clone().into(), serde_json::to_value(&req.changes).map_err(|_| AppError::bad("changes"))?.into(), user.0.id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("variation"))?;
    let vid: Uuid = r.try_get("", "id")?;
    svc::audit(&txn, user.0.id, Some(id), "variation", Some(vid), "requested", format!("Variation requested: {title}"), &reason, None, None).await?;
    done(&state, txn, id).await
}

/// `POST /api/construction/variations/{id}/decide`: by someone with ApproveVariations other than the
/// requester. Approving applies its changes and captures a Revised baseline, in the same transaction.
async fn decide_variation(State(state): State<AppState>, user: CurrentUser, Path(vid): Path<Uuid>, Json(req): Json<DecideRequest>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::ApproveVariations)?;
    let txn = state.db.begin().await?;
    let id = owner(&txn, "cp_variations", vid).await?;
    let item = project(&txn, &user, id, ProjectRole::Viewer).await?;
    let v = sched::one_variation(&txn, vid).await?;
    if v.state != VariationState::Requested {
        return Err(AppError::bad("This variation was already decided."));
    }
    if v.requested_by == user.0.id {
        return Err(AppError::forbidden("Someone other than the requester decides a variation."));
    }
    if !req.approve && req.note.trim().is_empty() {
        return Err(AppError::bad("Say why the variation is rejected."));
    }
    let outcome = if req.approve { VariationState::Approved } else { VariationState::Rejected };
    txn.execute(st(
        "UPDATE cp_variations SET state = $2, decided_by = $3, decided_at = now(), decision_note = $4 WHERE id = $1",
        vec![vid.into(), enc(&outcome).into(), user.0.id.into(), req.note.trim().into()],
    ))
    .await?;
    if req.approve {
        for c in &v.changes {
            txn.execute(st(
                "UPDATE cp_activities SET duration_days = COALESCE($2, duration_days), planned_start = COALESCE($3, planned_start)
                 WHERE id = $1 AND work_item_id = $4 AND archived_at IS NULL",
                vec![c.activity_id.into(), c.duration_days.into(), c.planned_start.into(), id.into()],
            ))
            .await?;
        }
        sched::capture_baseline(&txn, &item, user.0.id, Some(vid), today(Utc::now())).await?;
    }
    let verb = if req.approve { "approved" } else { "rejected" };
    svc::audit(&txn, user.0.id, Some(id), "variation", Some(vid), verb, format!("Variation {verb}: {}", v.title), req.note.trim(), None, None).await?;
    done(&state, txn, id).await
}

/// `POST /api/construction/projects/{id}/inspections`: a request, for an activity or the whole project.
async fn request_inspection(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<RequestInspection>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::RecordDailyProgress)?;
    let title = trimmed(&req.title, "inspection's title", 200)?;
    let txn = state.db.begin().await?;
    project(&txn, &user, id, ProjectRole::Encoder).await?;
    if let Some(a) = req.activity_id {
        activity_in(&txn, id, a).await?;
    }
    let r = txn
        .query_one(st(
            "INSERT INTO cp_inspections (work_item_id, activity_id, title, requested_by) VALUES ($1, $2, $3, $4) RETURNING id",
            vec![id.into(), req.activity_id.into(), title.clone().into(), user.0.id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("inspection"))?;
    let iid: Uuid = r.try_get("", "id")?;
    svc::audit(&txn, user.0.id, Some(id), "inspection", Some(iid), "requested", format!("Inspection requested: {title}"), "", None, None).await?;
    done(&state, txn, id).await
}

/// `POST /api/construction/inspections/{id}/decide`: passed or failed by a verifier other than the
/// requester. A failure needs a note and raises a deficiency with it.
async fn decide_inspection(State(state): State<AppState>, user: CurrentUser, Path(iid): Path<Uuid>, Json(req): Json<DecideRequest>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::VerifyAccomplishments)?;
    let txn = state.db.begin().await?;
    let id = owner(&txn, "cp_inspections", iid).await?;
    project(&txn, &user, id, ProjectRole::Supervisor).await?;
    let r = txn.query_one(st("SELECT state, requested_by, title, activity_id FROM cp_inspections WHERE id = $1", vec![iid.into()])).await?.ok_or_else(|| AppError::not_found("inspection"))?;
    if r.try_get::<String>("", "state")? != "Requested" {
        return Err(AppError::bad("This inspection was already decided."));
    }
    if r.try_get::<Uuid>("", "requested_by")? == user.0.id {
        return Err(AppError::forbidden("Someone other than the requester decides an inspection."));
    }
    let note = req.note.trim().to_string();
    if !req.approve && note.is_empty() {
        return Err(AppError::bad("Say what failed; it becomes the deficiency to fix."));
    }
    let outcome = if req.approve { InspectionState::Passed } else { InspectionState::Failed };
    txn.execute(st(
        "UPDATE cp_inspections SET state = $2, decided_by = $3, decided_at = clock_timestamp(), note = $4 WHERE id = $1",
        vec![iid.into(), enc(&outcome).into(), user.0.id.into(), note.clone().into()],
    ))
    .await?;
    if !req.approve {
        let activity: Option<Uuid> = r.try_get("", "activity_id")?;
        txn.execute(st(
            "INSERT INTO cp_deficiencies (work_item_id, inspection_id, activity_id, description, raised_by) VALUES ($1, $2, $3, $4, $5)",
            vec![id.into(), iid.into(), activity.into(), note.clone().into(), user.0.id.into()],
        ))
        .await?;
    }
    let title: String = r.try_get("", "title")?;
    let verb = if req.approve { "passed" } else { "failed" };
    svc::audit(&txn, user.0.id, Some(id), "inspection", Some(iid), verb, format!("Inspection {verb}: {title}"), &note, None, None).await?;
    done(&state, txn, id).await
}

/// `POST /api/construction/projects/{id}/deficiencies`
async fn raise_deficiency(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<RaiseDeficiency>) -> AppResult<Json<ProjectSchedule>> {
    if !user.0.can(Permission::VerifyAccomplishments) {
        user.require(Permission::RecordDailyProgress)?;
    }
    let description = trimmed(&req.description, "deficiency", 2000)?;
    let txn = state.db.begin().await?;
    project(&txn, &user, id, ProjectRole::Encoder).await?;
    if let Some(a) = req.activity_id {
        activity_in(&txn, id, a).await?;
    }
    let r = txn
        .query_one(st(
            "INSERT INTO cp_deficiencies (work_item_id, activity_id, description, raised_by) VALUES ($1, $2, $3, $4) RETURNING id",
            vec![id.into(), req.activity_id.into(), description.clone().into(), user.0.id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("deficiency"))?;
    let did: Uuid = r.try_get("", "id")?;
    svc::audit(&txn, user.0.id, Some(id), "deficiency", Some(did), "raised", format!("Deficiency raised: {description}"), "", None, None).await?;
    done(&state, txn, id).await
}

/// The deficiency, locked and checked against the version it was loaded at: (project, state, fixer).
async fn deficiency(txn: &DatabaseTransaction, user: &CurrentUser, did: Uuid, version: i32, need: ProjectRole) -> AppResult<(Uuid, DeficiencyState, Option<Uuid>)> {
    let id = owner(txn, "cp_deficiencies", did).await?;
    project(txn, user, id, need).await?;
    let r = txn.query_one(st("SELECT state, fixed_by, version FROM cp_deficiencies WHERE id = $1", vec![did.into()])).await?.ok_or_else(|| AppError::not_found("deficiency"))?;
    if r.try_get::<i32>("", "version")? != version {
        return Err(AppError::Conflict(STALE.into()));
    }
    let now: DeficiencyState = try_dec(&r.try_get::<String>("", "state")?).ok_or_else(|| unreadable("deficiency"))?;
    Ok((id, now, r.try_get("", "fixed_by")?))
}

/// `POST /api/construction/deficiencies/{id}/fix`
async fn fix_deficiency(State(state): State<AppState>, user: CurrentUser, Path(did): Path<Uuid>, Json(req): Json<DeficiencyAction>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::RecordDailyProgress)?;
    let txn = state.db.begin().await?;
    let (id, now, _) = deficiency(&txn, &user, did, req.version, ProjectRole::Encoder).await?;
    if now != DeficiencyState::Open {
        return Err(AppError::bad("Only an open deficiency can be marked fixed."));
    }
    txn.execute(st("UPDATE cp_deficiencies SET state = 'Fixed', fixed_by = $2, fixed_at = now(), note = $3 WHERE id = $1", vec![did.into(), user.0.id.into(), req.note.trim().into()])).await?;
    svc::audit(&txn, user.0.id, Some(id), "deficiency", Some(did), "fixed", "Deficiency marked fixed".into(), req.note.trim(), None, None).await?;
    done(&state, txn, id).await
}

/// `POST /api/construction/deficiencies/{id}/verify`: by a verifier other than whoever fixed it.
async fn verify_deficiency(State(state): State<AppState>, user: CurrentUser, Path(did): Path<Uuid>, Json(req): Json<DeficiencyAction>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::VerifyAccomplishments)?;
    let txn = state.db.begin().await?;
    let (id, now, fixer) = deficiency(&txn, &user, did, req.version, ProjectRole::Supervisor).await?;
    if now != DeficiencyState::Fixed {
        return Err(AppError::bad("Only a fixed deficiency can be verified."));
    }
    if fixer == Some(user.0.id) {
        return Err(AppError::forbidden("Someone other than whoever fixed it verifies the fix."));
    }
    txn.execute(st("UPDATE cp_deficiencies SET state = 'Verified', verified_by = $2, verified_at = now(), note = $3 WHERE id = $1", vec![did.into(), user.0.id.into(), req.note.trim().into()])).await?;
    svc::audit(&txn, user.0.id, Some(id), "deficiency", Some(did), "verified", "Deficiency fix verified".into(), req.note.trim(), None, None).await?;
    done(&state, txn, id).await
}

/// `POST /api/construction/deficiencies/{id}/reopen`: the fix didn't hold (a reason is required).
async fn reopen_deficiency(State(state): State<AppState>, user: CurrentUser, Path(did): Path<Uuid>, Json(req): Json<DeficiencyAction>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::VerifyAccomplishments)?;
    let note = trimmed(&req.note, "reason", 2000)?;
    let txn = state.db.begin().await?;
    let (id, now, _) = deficiency(&txn, &user, did, req.version, ProjectRole::Supervisor).await?;
    if now == DeficiencyState::Open {
        return Err(AppError::bad("This deficiency is already open."));
    }
    txn.execute(st(
        "UPDATE cp_deficiencies SET state = 'Open', fixed_by = NULL, fixed_at = NULL, verified_by = NULL, verified_at = NULL, note = $2 WHERE id = $1",
        vec![did.into(), note.clone().into()],
    ))
    .await?;
    svc::audit(&txn, user.0.id, Some(id), "deficiency", Some(did), "reopened", "Deficiency reopened".into(), &note, None, None).await?;
    done(&state, txn, id).await
}

/// `POST /api/construction/projects/{id}/assignments`: a worker on an activity for a day.
async fn assign_crew(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<AssignCrewRequest>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::ManageConstructionSchedule)?;
    let txn = state.db.begin().await?;
    project(&txn, &user, id, ProjectRole::Manager).await?;
    let code = activity_in(&txn, id, req.activity_id).await?;
    let workers = sched::worker_names(&txn).await?;
    let Some((name, false)) = workers.get(&req.worker_id).cloned() else {
        return Err(AppError::bad("That worker isn't in the active workforce."));
    };
    let made = txn
        .execute(st(
            "INSERT INTO cp_assignments (work_item_id, activity_id, worker_id, day, created_by) VALUES ($1, $2, $3, $4, $5) ON CONFLICT DO NOTHING",
            vec![id.into(), req.activity_id.into(), req.worker_id.into(), req.day.into(), user.0.id.into()],
        ))
        .await?
        .rows_affected();
    if made == 0 {
        return Err(AppError::bad(format!("{name} is already on {code} that day.")));
    }
    // The name stays out of the audit row (personnel data lives in the sealed profile).
    svc::audit(&txn, user.0.id, Some(id), "assignment", None, "added", format!("A worker assigned to {code} on {}", req.day), "", None, Some(json!({ "worker_id": req.worker_id }))).await?;
    done(&state, txn, id).await
}

/// `DELETE /api/construction/assignments/{id}`
async fn unassign_crew(State(state): State<AppState>, user: CurrentUser, Path(aid): Path<Uuid>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::ManageConstructionSchedule)?;
    let txn = state.db.begin().await?;
    let id = owner(&txn, "cp_assignments", aid).await?;
    project(&txn, &user, id, ProjectRole::Manager).await?;
    txn.execute(st("DELETE FROM cp_assignments WHERE id = $1", vec![aid.into()])).await?;
    svc::audit(&txn, user.0.id, Some(id), "assignment", Some(aid), "removed", "Crew assignment removed".into(), "", None, None).await?;
    done(&state, txn, id).await
}

/// `POST /api/construction/projects/{id}/bookings`: equipment for a date range; refused when it overlaps
/// another booking of the same asset (any project), checked under the asset's row lock.
async fn book_equipment(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<BookEquipmentRequest>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::ManageConstructionSchedule)?;
    if req.ends_on < req.starts_on || (req.ends_on - req.starts_on).num_days() > MAX_SPAN {
        return Err(AppError::bad("The booking ends before it starts, or runs longer than ten years."));
    }
    let txn = state.db.begin().await?;
    project(&txn, &user, id, ProjectRole::Manager).await?;
    if let Some(a) = req.activity_id {
        activity_in(&txn, id, a).await?;
    }
    let asset = txn.query_one(st("SELECT name FROM assets WHERE id = $1 FOR UPDATE", vec![req.asset_id.into()])).await?.ok_or_else(|| AppError::not_found("equipment"))?;
    let name: String = asset.try_get("", "name")?;
    if let Some(r) = txn
        .query_one(st(
            "SELECT starts_on, ends_on FROM cp_equipment_bookings WHERE asset_id = $1 AND starts_on <= $3 AND ends_on >= $2 ORDER BY starts_on LIMIT 1",
            vec![req.asset_id.into(), req.starts_on.into(), req.ends_on.into()],
        ))
        .await?
    {
        let (s, e): (NaiveDate, NaiveDate) = (r.try_get("", "starts_on")?, r.try_get("", "ends_on")?);
        return Err(AppError::Conflict(format!("{name} is already booked from {s} to {e}.")));
    }
    let r = txn
        .query_one(st(
            "INSERT INTO cp_equipment_bookings (work_item_id, activity_id, asset_id, starts_on, ends_on, created_by) VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
            vec![id.into(), req.activity_id.into(), req.asset_id.into(), req.starts_on.into(), req.ends_on.into(), user.0.id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("booking"))?;
    let bid: Uuid = r.try_get("", "id")?;
    svc::audit(&txn, user.0.id, Some(id), "booking", Some(bid), "added", format!("{name} booked {} to {}", req.starts_on, req.ends_on), "", None, None).await?;
    done(&state, txn, id).await
}

/// `DELETE /api/construction/bookings/{id}`
async fn cancel_booking(State(state): State<AppState>, user: CurrentUser, Path(bid): Path<Uuid>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::ManageConstructionSchedule)?;
    let txn = state.db.begin().await?;
    let id = owner(&txn, "cp_equipment_bookings", bid).await?;
    project(&txn, &user, id, ProjectRole::Manager).await?;
    txn.execute(st("DELETE FROM cp_equipment_bookings WHERE id = $1", vec![bid.into()])).await?;
    svc::audit(&txn, user.0.id, Some(id), "booking", Some(bid), "removed", "Equipment booking cancelled".into(), "", None, None).await?;
    done(&state, txn, id).await
}

/// `POST /api/construction/alerts/{id}/acknowledge`: someone is on it (it stops escalating; it stays open
/// until its condition clears).
async fn acknowledge_alert(State(state): State<AppState>, user: CurrentUser, Path(lid): Path<Uuid>, Json(req): Json<AlertActionRequest>) -> AppResult<Json<ProjectSchedule>> {
    if !user.0.can(Permission::ManageConstructionSchedule) {
        user.require(Permission::VerifyAccomplishments)?;
    }
    let txn = state.db.begin().await?;
    let id = owner(&txn, "cp_alerts", lid).await?;
    project(&txn, &user, id, ProjectRole::Supervisor).await?;
    let n = txn
        .execute(st(
            "UPDATE cp_alerts SET state = 'Acknowledged', acknowledged_by = $2, acknowledged_at = now(), note = $3 WHERE id = $1 AND state = 'Open'",
            vec![lid.into(), user.0.id.into(), req.note.trim().into()],
        ))
        .await?
        .rows_affected();
    if n == 0 {
        return Err(AppError::bad("This alert isn't open any more."));
    }
    svc::audit(&txn, user.0.id, Some(id), "alert", Some(lid), "acknowledged", "Alert acknowledged".into(), req.note.trim(), None, None).await?;
    done(&state, txn, id).await
}

/// `POST /api/construction/alerts/{id}/resolve`: closed by hand with a reason (the sweep won't raise the
/// same alert again).
async fn resolve_alert(State(state): State<AppState>, user: CurrentUser, Path(lid): Path<Uuid>, Json(req): Json<AlertActionRequest>) -> AppResult<Json<ProjectSchedule>> {
    user.require(Permission::ManageConstructionSchedule)?;
    let note = trimmed(&req.note, "reason", 2000)?;
    let txn = state.db.begin().await?;
    let id = owner(&txn, "cp_alerts", lid).await?;
    project(&txn, &user, id, ProjectRole::Manager).await?;
    let n = txn
        .execute(st(
            "UPDATE cp_alerts SET state = 'Resolved', resolved_by = $2, resolved_at = now(), note = $3 WHERE id = $1 AND state <> 'Resolved'",
            vec![lid.into(), user.0.id.into(), note.clone().into()],
        ))
        .await?
        .rows_affected();
    if n == 0 {
        return Err(AppError::bad("This alert is already resolved."));
    }
    svc::audit(&txn, user.0.id, Some(id), "alert", Some(lid), "resolved", "Alert resolved".into(), &note, None, None).await?;
    done(&state, txn, id).await
}
