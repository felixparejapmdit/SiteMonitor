//! `/api/construction/*` daily reporting (Phase 28 / B3): the Daily Updates queue, a day's report and its
//! entries, verification, the explicit switch to activity progress, and publications.
//!
//! Every write checks its permission and the project's team role (`require_project`), runs in one
//! transaction with its audit row, and tells other devices only after the commit. Rules:
//! - Entries are incremental and counted once per device event (`UNIQUE(activity_id, client_event_id)`).
//! - D5: a recorder may change their own entry for 900 s (server clock, from the original time); after that
//!   only a reversal with a reason, which is verified like any entry.
//! - Nobody verifies a report they sent or that holds an entry they recorded (refused, never a 500).
//! - A missing report is never zero: a day is explicitly work, no work, curing, blocked or non-working.

use axum::extract::{Path, Query, State};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::{NaiveDate, Utc};
use sea_orm::{ConnectionTrait, EntityTrait, TransactionTrait};
use serde::Deserialize;
use serde_json::json;
use shared::construction::*;
use shared::ws::DataScope;
use shared::Permission;
use uuid::Uuid;

use crate::convert::{enc, try_dec};
use crate::entities::work_item;
use crate::error::{AppError, AppResult};
use crate::services::construction::{self as svc, st};
use crate::services::construction_daily as daily;
use crate::state::{AppState, CurrentUser};

/// Entries and verification move the percentage, so the project lists refresh too.
const PLAN: &[DataScope] = &[DataScope::Construction, DataScope::WorkItems];
const REPORTS: &[DataScope] = &[DataScope::Construction];
const STALE: &str = "This was changed by someone else. Reload it and try again.";
const SENT: &str = "This day's report was already sent. Ask its verifier to return it first.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/construction/daily", get(queue))
        .route("/construction/projects/{id}/daily/{date}", get(day).put(save_day))
        .route("/construction/projects/{id}/daily/{date}/entries", post(record))
        .route("/construction/projects/{id}/daily/{date}/photos", post(add_photo))
        .route("/construction/projects/{id}/daily/{date}/submit", post(submit))
        .route("/construction/projects/{id}/daily/{date}/verify", post(verify))
        .route("/construction/projects/{id}/daily/{date}/return", post(send_back))
        .route("/construction/entries/{id}", put(edit_entry))
        .route("/construction/entries/{id}/reverse", post(reverse_entry))
        .route("/construction/projects/{id}/mode", post(change_mode))
        .route("/construction/projects/{id}/publications", get(publications).post(publish))
        .route("/construction/publications/{id}", get(one_publication))
        .route("/construction/reports", get(consolidated))
}

/// The caller's role on the project's team (None: no team entry, or they manage every project).
async fn my_role<C: ConnectionTrait>(db: &C, user: &CurrentUser, id: Uuid) -> AppResult<Option<ProjectRole>> {
    if user.0.can(Permission::ManageProjects) {
        return Ok(None);
    }
    let row = db.query_one(st("SELECT role FROM cp_project_members WHERE work_item_id = $1 AND user_id = $2", vec![id.into(), user.0.id.into()])).await?;
    Ok(row.map(|r| r.try_get::<String>("", "role")).transpose()?.and_then(|r| try_dec(&r)))
}

/// Reports are for days that have started (estate time).
fn check_date(date: NaiveDate) -> AppResult<()> {
    if date > daily::today(Utc::now()) {
        return Err(AppError::bad("That day hasn't started yet."));
    }
    Ok(())
}

fn activities_mode(item: &work_item::Model) -> AppResult<()> {
    if try_dec::<ProgressMode>(&item.progress_mode) != Some(ProgressMode::Activities) {
        return Err(AppError::bad("This project still counts finished phases. Switch it to activity progress before recording quantities."));
    }
    Ok(())
}

async fn answer<C: ConnectionTrait>(db: &C, user: &CurrentUser, item: &work_item::Model, date: NaiveDate) -> AppResult<DailyReport> {
    let role = my_role(db, user, item.id).await?;
    daily::report(db, item, date, role).await
}

fn count(row: Option<sea_orm::QueryResult>) -> AppResult<i64> {
    Ok(row.map(|r| r.try_get::<i64>("", "n")).transpose()?.unwrap_or(0))
}

// ------------------------------------------------------------------ queue

/// `GET /api/construction/daily`: today's report and earlier late or returned ones for the projects this
/// person writes for, and sent reports waiting for someone who may verify them.
async fn queue(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<DailyQueue>> {
    user.require(Permission::ViewConstructionProgress)?;
    user.require_workspace(Some(shared::Domain::Construction))?;
    let today = daily::today(Utc::now());
    let rows = crate::routes::construction_portfolio::rows(&state.db, &user).await?;
    let bypass = user.0.can(Permission::ManageProjects);
    let mut out = DailyQueue { today: Some(today), ..Default::default() };
    for r in rows.iter().filter(|r| r.mode == ProgressMode::Activities) {
        let reach = |need: ProjectRole| bypass || r.role.is_some_and(|x| x >= need);
        let lines = state
            .db
            .query_all(st(
                "SELECT d.work_date, r.state, r.submitted_by, o.due_at, (o.late_at IS NOT NULL) AS late
                 FROM (SELECT $2::date AS work_date
                       UNION SELECT work_date FROM cp_obligations WHERE work_item_id = $1 AND late_at IS NOT NULL AND met_at IS NULL
                       UNION SELECT work_date FROM cp_daily_reports WHERE work_item_id = $1 AND state IN ('Submitted','Returned')) d
                 LEFT JOIN cp_daily_reports r ON r.work_item_id = $1 AND r.work_date = d.work_date
                 LEFT JOIN cp_obligations o ON o.work_item_id = $1 AND o.work_date = d.work_date
                 ORDER BY d.work_date",
                vec![r.id.into(), today.into()],
            ))
            .await?;
        for l in lines {
            let state_now: Option<ReportState> = l.try_get::<Option<String>>("", "state")?.as_deref().and_then(try_dec);
            let line = QueueItem {
                work_item_id: r.id,
                title: r.title.clone(),
                work_date: l.try_get("", "work_date")?,
                state: state_now,
                due_at: l.try_get("", "due_at")?,
                late: l.try_get::<Option<bool>>("", "late")?.unwrap_or(false),
                role: r.role,
                submitted_by: l.try_get("", "submitted_by")?,
            };
            if state_now == Some(ReportState::Submitted) {
                if user.0.can(Permission::VerifyAccomplishments) && reach(ProjectRole::Supervisor) {
                    out.to_verify.push(line);
                }
            } else if state_now != Some(ReportState::Verified)
                && user.0.can(Permission::RecordDailyProgress)
                && reach(ProjectRole::Encoder)
                && r.status == shared::WorkStatus::InProgress
            {
                out.to_write.push(line);
            }
        }
    }
    Ok(Json(out))
}

// ------------------------------------------------------------------ a day's report

async fn day(State(state): State<AppState>, user: CurrentUser, Path((id, date)): Path<(Uuid, NaiveDate)>) -> AppResult<Json<DailyReport>> {
    let item = svc::require_project(&state.db, &user, id, ProjectRole::Viewer).await?;
    Ok(Json(answer(&state.db, &user, &item, date).await?))
}

/// `PUT .../daily/{date}`: the report's own fields, kept as a server draft until it is sent.
async fn save_day(State(state): State<AppState>, user: CurrentUser, Path((id, date)): Path<(Uuid, NaiveDate)>, Json(req): Json<SaveReportRequest>) -> AppResult<Json<DailyReport>> {
    user.require(Permission::RecordDailyProgress)?;
    user.limit("daily-save", 60)?;
    check_report_form(&req).map_err(AppError::bad)?;
    check_date(date)?;
    let txn = state.db.begin().await?;
    let item = svc::require_project(&txn, &user, id, ProjectRole::Encoder).await?;
    let (rid, state_now) = match daily::locked_report(&txn, id, date).await? {
        Some((rid, s, v)) => {
            if req.version != Some(v) {
                return Err(AppError::Conflict(STALE.into()));
            }
            (rid, s)
        }
        None if req.version.is_none() => {
            let (rid, s, _) = daily::ensure_report(&txn, id, date, user.0.id).await?;
            (rid, s)
        }
        None => return Err(AppError::Conflict(STALE.into())),
    };
    if !state_now.open() {
        return Err(AppError::Conflict(SENT.into()));
    }
    txn.execute(st(
        "UPDATE cp_daily_reports SET day_kind = $2, workers = $3, hours_e4 = $4, blockers = $5, inspection_concern = $6, materials_concern = $7, notes = $8 WHERE id = $1",
        vec![
            rid.into(),
            enc(&req.day_kind).into(),
            req.workers.into(),
            req.hours_e4.into(),
            req.blockers.trim().into(),
            req.inspection_concern.trim().into(),
            req.materials_concern.trim().into(),
            req.notes.trim().into(),
        ],
    ))
    .await?;
    let out = answer(&txn, &user, &item, date).await?;
    txn.commit().await?;
    state.hub.changed(REPORTS).await;
    Ok(Json(out))
}

/// `POST .../daily/{date}/entries`: an incremental quantity for one planned activity.
async fn record(State(state): State<AppState>, user: CurrentUser, Path((id, date)): Path<(Uuid, NaiveDate)>, Json(req): Json<RecordEntryRequest>) -> AppResult<Json<DailyReport>> {
    user.require(Permission::RecordDailyProgress)?;
    user.limit("daily-entry", 120)?;
    check_entry(req.qty, &req.note, req.workers, req.hours_e4).map_err(AppError::bad)?;
    check_date(date)?;
    let txn = state.db.begin().await?;
    let item = svc::require_project(&txn, &user, id, ProjectRole::Encoder).await?;
    activities_mode(&item)?;
    txn.execute(st("SELECT 1 FROM work_items WHERE id = $1 FOR UPDATE", vec![id.into()])).await?;
    let act = txn
        .query_one(st("SELECT code, source, archived_at IS NOT NULL AS archived FROM cp_activities WHERE id = $1 AND work_item_id = $2", vec![req.activity_id.into(), id.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("activity"))?;
    if act.try_get::<String>("", "source")? != "Plan" || act.try_get::<bool>("", "archived")? {
        return Err(AppError::bad("Quantities go on planned activities that are still in use."));
    }
    let (rid, state_now, _) = daily::ensure_report(&txn, id, date, user.0.id).await?;
    if !state_now.open() {
        return Err(AppError::Conflict(SENT.into()));
    }
    let made = txn
        .query_one(st(
            "INSERT INTO cp_accomplishments (activity_id, work_item_id, work_date, qty_e4, state, client_event_id, recorded_by, report_id, note, workers, hours_e4)
             VALUES ($1, $2, $3, $4, 'Recorded', $5, $6, $7, $8, $9, $10)
             ON CONFLICT (activity_id, client_event_id) DO NOTHING RETURNING id",
            vec![
                req.activity_id.into(),
                id.into(),
                date.into(),
                req.qty.0.into(),
                req.client_event_id.into(),
                user.0.id.into(),
                rid.into(),
                req.note.trim().into(),
                req.workers.into(),
                req.hours_e4.into(),
            ],
        ))
        .await?;
    // A repeat of the same device event changes nothing and answers with the report as it is.
    if let Some(row) = made {
        let eid: Uuid = row.try_get("", "id")?;
        svc::recalc(&txn, id).await?;
        let code: String = act.try_get("", "code")?;
        svc::audit(&txn, user.0.id, Some(id), "entry", Some(eid), "recorded", format!("{code} on {date}"), "", None, Some(json!({ "qty_e4": req.qty.0, "date": date }))).await?;
    }
    let out = answer(&txn, &user, &item, date).await?;
    txn.commit().await?;
    state.hub.changed(PLAN).await;
    Ok(Json(out))
}

async fn add_photo(State(state): State<AppState>, user: CurrentUser, Path((id, date)): Path<(Uuid, NaiveDate)>, Json(req): Json<AddReportPhotoRequest>) -> AppResult<Json<DailyReport>> {
    user.require(Permission::RecordDailyProgress)?;
    check_date(date)?;
    if req.caption.chars().count() > 200 {
        return Err(AppError::bad("A caption can be up to 200 characters."));
    }
    svc::require_project(&state.db, &user, id, ProjectRole::Encoder).await?;
    let url = crate::services::media::save_data_url(&state.upload_dir, "photos", &req.data_url).await?;
    let txn = state.db.begin().await?;
    let item = svc::require_project(&txn, &user, id, ProjectRole::Encoder).await?;
    let (rid, state_now, _) = daily::ensure_report(&txn, id, date, user.0.id).await?;
    if !state_now.open() {
        return Err(AppError::Conflict(SENT.into()));
    }
    txn.execute(st(
        "INSERT INTO cp_report_photos (report_id, work_item_id, url, caption, uploaded_by) VALUES ($1, $2, $3, $4, $5)",
        vec![rid.into(), id.into(), url.into(), req.caption.trim().into(), user.0.id.into()],
    ))
    .await?;
    let out = answer(&txn, &user, &item, date).await?;
    txn.commit().await?;
    state.hub.changed(REPORTS).await;
    Ok(Json(out))
}

/// The locked report for an action, checked against the version the person saw.
async fn for_action<C: ConnectionTrait>(db: &C, id: Uuid, date: NaiveDate, version: i32) -> AppResult<(Uuid, ReportState)> {
    let (rid, state_now, v) = daily::locked_report(db, id, date).await?.ok_or_else(|| AppError::not_found("report"))?;
    if v != version {
        return Err(AppError::Conflict(STALE.into()));
    }
    Ok((rid, state_now))
}

async fn submit(State(state): State<AppState>, user: CurrentUser, Path((id, date)): Path<(Uuid, NaiveDate)>, Json(req): Json<ReportActionRequest>) -> AppResult<Json<DailyReport>> {
    user.require(Permission::RecordDailyProgress)?;
    check_date(date)?;
    let txn = state.db.begin().await?;
    let item = svc::require_project(&txn, &user, id, ProjectRole::Encoder).await?;
    let (rid, state_now) = for_action(&txn, id, date, req.version).await?;
    if !state_now.open() {
        return Err(AppError::Conflict("This report was already sent.".into()));
    }
    let row = txn.query_one(st("SELECT day_kind, blockers FROM cp_daily_reports WHERE id = $1", vec![rid.into()])).await?.ok_or_else(|| AppError::not_found("report"))?;
    let kind: DayKind = try_dec(&row.try_get::<String>("", "day_kind")?).unwrap_or_default();
    let blockers: String = row.try_get("", "blockers")?;
    check_submit(kind, &blockers).map_err(AppError::bad)?;
    let now = Utc::now();
    txn.execute(st(
        "UPDATE cp_daily_reports SET state = 'Submitted', submitted_by = $2, submitted_at = $3, return_reason = '' WHERE id = $1",
        vec![rid.into(), user.0.id.into(), now.into()],
    ))
    .await?;
    // Met now; a late mark made earlier stays (late history is kept).
    txn.execute(st("UPDATE cp_obligations SET met_at = $3 WHERE work_item_id = $1 AND work_date = $2 AND met_at IS NULL", vec![id.into(), date.into(), now.into()])).await?;
    svc::audit(&txn, user.0.id, Some(id), "report", Some(rid), "submitted", format!("Daily update for {date} sent ({})", kind.label()), "", None, None).await?;
    if kind == DayKind::Blocked {
        daily::tell_blocked(&txn, &item, date, &blockers).await?;
    }
    let out = answer(&txn, &user, &item, date).await?;
    txn.commit().await?;
    state.hub.changed(REPORTS).await;
    Ok(Json(out))
}

/// Verifies a sent report and every entry on it. Not by the person who sent it, and not by anyone who
/// recorded one of its entries (the database refuses self-verification too).
async fn verify(State(state): State<AppState>, user: CurrentUser, Path((id, date)): Path<(Uuid, NaiveDate)>, Json(req): Json<ReportActionRequest>) -> AppResult<Json<DailyReport>> {
    user.require(Permission::VerifyAccomplishments)?;
    let txn = state.db.begin().await?;
    let item = svc::require_project(&txn, &user, id, ProjectRole::Supervisor).await?;
    txn.execute(st("SELECT 1 FROM work_items WHERE id = $1 FOR UPDATE", vec![id.into()])).await?;
    let (rid, state_now) = for_action(&txn, id, date, req.version).await?;
    if state_now != ReportState::Submitted {
        return Err(AppError::Conflict("Only a sent report can be verified.".into()));
    }
    let who = txn.query_one(st("SELECT submitted_by FROM cp_daily_reports WHERE id = $1", vec![rid.into()])).await?.ok_or_else(|| AppError::not_found("report"))?;
    if who.try_get::<Option<Uuid>>("", "submitted_by")? == Some(user.0.id) {
        return Err(AppError::forbidden("You sent this report, so someone else must verify it."));
    }
    let mine = count(txn.query_one(st("SELECT COUNT(*) AS n FROM cp_accomplishments WHERE report_id = $1 AND recorded_by = $2", vec![rid.into(), user.0.id.into()])).await?)?;
    if mine > 0 {
        return Err(AppError::forbidden("You recorded some of this report's entries, so someone else must verify it."));
    }
    let now = Utc::now();
    let n = txn
        .execute(st(
            "UPDATE cp_accomplishments SET state = 'Verified', verified_by = $2, verified_at = $3 WHERE report_id = $1 AND state = 'Recorded'",
            vec![rid.into(), user.0.id.into(), now.into()],
        ))
        .await?
        .rows_affected();
    txn.execute(st("UPDATE cp_daily_reports SET state = 'Verified', verified_by = $2, verified_at = $3 WHERE id = $1", vec![rid.into(), user.0.id.into(), now.into()])).await?;
    let before = item.calculated_progress;
    let after = svc::recalc(&txn, id).await?;
    svc::audit(&txn, user.0.id, Some(id), "report", Some(rid), "verified", format!("Daily update for {date} verified ({n} entries)"), "", Some(json!({ "progress": before })), Some(json!({ "progress": after })))
        .await?;
    let item = crate::entities::prelude::WorkItems::find_by_id(id).one(&txn).await?.ok_or_else(|| AppError::not_found("project"))?;
    let out = answer(&txn, &user, &item, date).await?;
    txn.commit().await?;
    state.hub.changed(PLAN).await;
    Ok(Json(out))
}

async fn send_back(State(state): State<AppState>, user: CurrentUser, Path((id, date)): Path<(Uuid, NaiveDate)>, Json(req): Json<ReportActionRequest>) -> AppResult<Json<DailyReport>> {
    user.require(Permission::VerifyAccomplishments)?;
    let reason = req.reason.trim();
    if reason.is_empty() || reason.chars().count() > MAX_TEXT {
        return Err(AppError::bad("Say what needs changing (up to 2 000 characters)."));
    }
    let txn = state.db.begin().await?;
    let item = svc::require_project(&txn, &user, id, ProjectRole::Supervisor).await?;
    let (rid, state_now) = for_action(&txn, id, date, req.version).await?;
    if state_now != ReportState::Submitted {
        return Err(AppError::Conflict("Only a sent report can be returned.".into()));
    }
    txn.execute(st("UPDATE cp_daily_reports SET state = 'Returned', return_reason = $2 WHERE id = $1", vec![rid.into(), reason.into()])).await?;
    svc::audit(&txn, user.0.id, Some(id), "report", Some(rid), "returned", format!("Daily update for {date} returned"), reason, None, None).await?;
    let out = answer(&txn, &user, &item, date).await?;
    txn.commit().await?;
    state.hub.changed(REPORTS).await;
    Ok(Json(out))
}

// ------------------------------------------------------------------ entries (D5)

async fn locked_entry<C: ConnectionTrait>(db: &C, id: Uuid) -> AppResult<sea_orm::QueryResult> {
    db.query_one(st(
        "SELECT c.id, c.work_item_id, c.report_id, c.work_date, c.qty_e4, c.state, c.reverses_id, c.recorded_by, c.recorded_at, c.version, a.code
         FROM cp_accomplishments c JOIN cp_activities a ON a.id = c.activity_id WHERE c.id = $1 FOR UPDATE OF c",
        vec![id.into()],
    ))
    .await?
    .ok_or_else(|| AppError::not_found("entry"))
}

/// `PUT /api/construction/entries/{id}`: its recorder, within 15 minutes of recording it, while still recorded.
async fn edit_entry(State(state): State<AppState>, user: CurrentUser, Path(eid): Path<Uuid>, Json(req): Json<EditEntryRequest>) -> AppResult<Json<DailyReport>> {
    user.require(Permission::RecordDailyProgress)?;
    check_entry(req.qty, &req.note, req.workers, req.hours_e4).map_err(AppError::bad)?;
    let txn = state.db.begin().await?;
    let e = locked_entry(&txn, eid).await?;
    let id: Uuid = e.try_get("", "work_item_id")?;
    let item = svc::require_project(&txn, &user, id, ProjectRole::Encoder).await?;
    if e.try_get::<i32>("", "version")? != req.version {
        return Err(AppError::Conflict(STALE.into()));
    }
    if e.try_get::<Option<Uuid>>("", "reverses_id")?.is_some() {
        return Err(AppError::bad("A reversal can't be changed."));
    }
    // Changing an entry already taken back would count a difference nobody recorded.
    if count(txn.query_one(st("SELECT COUNT(*) AS n FROM cp_accomplishments WHERE reverses_id = $1 AND state <> 'Rejected'", vec![eid.into()])).await?)? > 0 {
        return Err(AppError::Conflict("This entry was taken back, so it can't be changed. Record the right quantity again instead.".into()));
    }
    let state_now: AccomplishmentState = try_dec(&e.try_get::<String>("", "state")?).unwrap_or(AccomplishmentState::Verified);
    if !may_edit_entry(e.try_get("", "recorded_by")?, user.0.id, state_now, e.try_get("", "recorded_at")?, Utc::now()) {
        return Err(AppError::forbidden("Only its recorder can change an entry, within 15 minutes and before it is verified. Reverse it instead, with a reason."));
    }
    let date: NaiveDate = e.try_get("", "work_date")?;
    let (_, report_state, _) = daily::locked_report(&txn, id, date).await?.ok_or_else(|| AppError::not_found("report"))?;
    if !report_state.open() {
        return Err(AppError::Conflict(SENT.into()));
    }
    let before: i64 = e.try_get("", "qty_e4")?;
    txn.execute(st(
        "UPDATE cp_accomplishments SET qty_e4 = $2, note = $3, workers = $4, hours_e4 = $5, version = version + 1 WHERE id = $1",
        vec![eid.into(), req.qty.0.into(), req.note.trim().into(), req.workers.into(), req.hours_e4.into()],
    ))
    .await?;
    svc::recalc(&txn, id).await?;
    let code: String = e.try_get("", "code")?;
    svc::audit(&txn, user.0.id, Some(id), "entry", Some(eid), "changed", format!("{code} on {date}"), "", Some(json!({ "qty_e4": before })), Some(json!({ "qty_e4": req.qty.0 }))).await?;
    let out = answer(&txn, &user, &item, date).await?;
    txn.commit().await?;
    state.hub.changed(PLAN).await;
    Ok(Json(out))
}

/// `POST /api/construction/entries/{id}/reverse`: takes an entry back with a reason, as a new entry on
/// today's report (verified like any other). The original stays as it was.
async fn reverse_entry(State(state): State<AppState>, user: CurrentUser, Path(eid): Path<Uuid>, Json(req): Json<ReverseEntryRequest>) -> AppResult<Json<DailyReport>> {
    user.require(Permission::RecordDailyProgress)?;
    let reason = req.reason.trim();
    if reason.is_empty() || reason.chars().count() > MAX_TEXT {
        return Err(AppError::bad("Say why the entry is taken back (up to 2 000 characters)."));
    }
    let txn = state.db.begin().await?;
    let e = locked_entry(&txn, eid).await?;
    let id: Uuid = e.try_get("", "work_item_id")?;
    let item = svc::require_project(&txn, &user, id, ProjectRole::Encoder).await?;
    txn.execute(st("SELECT 1 FROM work_items WHERE id = $1 FOR UPDATE", vec![id.into()])).await?;
    if e.try_get::<Option<Uuid>>("", "reverses_id")?.is_some() {
        return Err(AppError::bad("A reversal can't be reversed. Record the quantity again instead."));
    }
    if try_dec::<AccomplishmentState>(&e.try_get::<String>("", "state")?) == Some(AccomplishmentState::Rejected) {
        return Err(AppError::bad("A rejected entry doesn't count, so there is nothing to take back."));
    }
    let taken = count(txn.query_one(st("SELECT COUNT(*) AS n FROM cp_accomplishments WHERE reverses_id = $1 AND state <> 'Rejected'", vec![eid.into()])).await?)?;
    if taken > 0 {
        return Err(AppError::Conflict("This entry was already taken back.".into()));
    }
    let today = daily::today(Utc::now());
    let (rid, state_now, _) = daily::ensure_report(&txn, id, today, user.0.id).await?;
    if !state_now.open() {
        return Err(AppError::Conflict("Today's report was already sent. Ask its verifier to return it first.".into()));
    }
    let qty: i64 = e.try_get("", "qty_e4")?;
    let made = txn
        .query_one(st(
            "INSERT INTO cp_accomplishments (activity_id, work_item_id, work_date, qty_e4, state, reverses_id, reason, client_event_id, recorded_by, report_id)
             SELECT activity_id, work_item_id, $2, -qty_e4, 'Recorded', id, $3, $4, $5, $6 FROM cp_accomplishments WHERE id = $1
             ON CONFLICT (activity_id, client_event_id) DO NOTHING RETURNING id",
            vec![eid.into(), today.into(), reason.into(), req.client_event_id.into(), user.0.id.into(), rid.into()],
        ))
        .await?;
    if let Some(row) = made {
        let rev: Uuid = row.try_get("", "id")?;
        svc::recalc(&txn, id).await?;
        let code: String = e.try_get("", "code")?;
        svc::audit(&txn, user.0.id, Some(id), "entry", Some(rev), "reversed", format!("{code}: took back {}", shared::money::Qty(qty)), reason, None, Some(json!({ "reverses": eid }))).await?;
    }
    let out = answer(&txn, &user, &item, today).await?;
    txn.commit().await?;
    state.hub.changed(PLAN).await;
    Ok(Json(out))
}

// ------------------------------------------------------------------ the explicit switch

/// `POST /api/construction/projects/{id}/mode`. To activities: each phase with planned activities stops
/// counting its milestone (archived, so the phase is its activities alone); phases without any keep it.
/// Back to phases: the milestones return. The answer shows the percentage before and after.
async fn change_mode(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ModeChangeRequest>) -> AppResult<Json<ModeChange>> {
    user.require(Permission::ManageConstructionSchedule)?;
    let reason = req.reason.trim();
    if reason.is_empty() || reason.chars().count() > MAX_TEXT {
        return Err(AppError::bad("Say why the project changes how its progress is counted."));
    }
    let txn = state.db.begin().await?;
    svc::require_project(&txn, &user, id, ProjectRole::Manager).await?;
    let row = txn
        .query_one(st("SELECT version, progress_mode, calculated_progress FROM work_items WHERE id = $1 FOR UPDATE", vec![id.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("project"))?;
    if row.try_get::<i32>("", "version")? != req.version {
        return Err(AppError::Conflict(STALE.into()));
    }
    let from: ProgressMode = try_dec(&row.try_get::<String>("", "progress_mode")?).unwrap_or_default();
    if from == req.mode {
        return Err(AppError::bad("The project already counts its progress this way."));
    }
    let before = row.try_get::<i32>("", "calculated_progress")?.clamp(0, 100) as u8;
    let after = daily::set_mode(&txn, id, req.mode).await?;
    let counted = if req.mode == ProgressMode::Activities { "activities" } else { "finished phases" };
    svc::audit(
        &txn,
        user.0.id,
        Some(id),
        "project",
        Some(id),
        "mode changed",
        format!("Progress now counted by {counted} ({before}% \u{2192} {after}%)"),
        reason,
        Some(json!({ "mode": from, "progress": before })),
        Some(json!({ "mode": req.mode, "progress": after })),
    )
    .await?;
    let version: i32 = txn.query_one(st("SELECT version FROM work_items WHERE id = $1", vec![id.into()])).await?.ok_or_else(|| AppError::not_found("project"))?.try_get("", "version")?;
    txn.commit().await?;
    state.hub.changed(PLAN).await;
    Ok(Json(ModeChange { mode: req.mode, before, after, version }))
}

// ------------------------------------------------------------------ publications

/// D9: the owner (VIP) reads the published reports of a capital project they can see, and nothing
/// else of construction progress (their other construction grants stay stripped in `access.rs`).
/// Everyone else needs the project's team (Viewer).
async fn reach_publications<C: ConnectionTrait>(db: &C, user: &CurrentUser, id: Uuid) -> AppResult<()> {
    if user.0.role == shared::UserRole::VipClient {
        user.require_job(db, id).await?;
        let item = work_item::Entity::find_by_id(id).one(db).await?.ok_or_else(|| AppError::not_found("project"))?;
        if item.stream != enc(&shared::WorkStream::CapitalProject) {
            return Err(AppError::not_found("project"));
        }
        return Ok(());
    }
    svc::require_project(db, user, id, ProjectRole::Viewer).await.map(|_| ())
}

async fn publications(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Vec<Publication>>> {
    reach_publications(&state.db, &user, id).await?;
    let rows = state
        .db
        .query_all(st(&format!("{} WHERE p.work_item_id = $1 ORDER BY p.period_start DESC, p.period, p.revision DESC LIMIT 200", daily::PUBLICATION_SELECT), vec![id.into()]))
        .await?;
    Ok(Json(rows.iter().map(daily::publication).collect::<AppResult<Vec<_>>>()?))
}

async fn publish(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<PublishRequest>) -> AppResult<Json<Publication>> {
    user.require(Permission::PublishProgressReports)?;
    if req.day > daily::today(Utc::now()) {
        return Err(AppError::bad("That period hasn't started yet."));
    }
    let txn = state.db.begin().await?;
    let item = svc::require_project(&txn, &user, id, ProjectRole::Supervisor).await?;
    let out = daily::publish(&txn, &item, req.period, req.day, Some(user.0.id)).await?;
    txn.commit().await?;
    state.hub.changed(REPORTS).await;
    Ok(Json(out))
}

async fn one_publication(State(state): State<AppState>, user: CurrentUser, Path(pid): Path<Uuid>) -> AppResult<Json<Publication>> {
    let row = state.db.query_one(st(&format!("{} WHERE p.id = $1", daily::PUBLICATION_SELECT), vec![pid.into()])).await?.ok_or_else(|| AppError::not_found("report"))?;
    let p = daily::publication(&row)?;
    reach_publications(&state.db, &user, p.work_item_id).await?;
    Ok(Json(p))
}

#[derive(Deserialize)]
struct ReportQuery {
    period: Period,
    day: NaiveDate,
}

/// `GET /api/construction/reports?period=&day=`: the latest revision of that period for every project
/// this person reaches (the consolidated report).
async fn consolidated(State(state): State<AppState>, user: CurrentUser, Query(q): Query<ReportQuery>) -> AppResult<Json<Vec<Publication>>> {
    user.require(Permission::ViewConstructionProgress)?;
    user.require_workspace(Some(shared::Domain::Construction))?;
    user.limit("consolidated-report", 60)?;
    let (start, _) = q.period.range(q.day);
    let reach: Vec<Uuid> = crate::routes::construction_portfolio::rows(&state.db, &user).await?.into_iter().map(|r| r.id).collect();
    let rows = state
        .db
        .query_all(st(
            &format!(
                "{} WHERE p.period = $1 AND p.period_start = $2
                   AND p.revision = (SELECT MAX(x.revision) FROM cp_publications x WHERE x.work_item_id = p.work_item_id AND x.period = p.period AND x.period_start = p.period_start)",
                daily::PUBLICATION_SELECT
            ),
            vec![enc(&q.period).into(), start.into()],
        ))
        .await?;
    let mut out = Vec::new();
    for r in &rows {
        let p = daily::publication(r)?;
        if reach.contains(&p.work_item_id) {
            out.push(p);
        }
    }
    out.sort_by(|a, b| a.snapshot.title.cmp(&b.snapshot.title));
    Ok(Json(out))
}
