//! Phase 1B: monitor assignments, checklist templates, inspection schedules,
//! their occurrences, and the serial-numbered paper form register.

use std::collections::{HashMap, HashSet};

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::Deserialize;
use serde_json::{json, Value};
use shared::maintenance::*;
use shared::Permission;
use uuid::Uuid;

use super::{count, exists, insert, need, need_any, next_seq, notify, row, rows, st, text_of, today, update, Scope};
use crate::error::{AppError, AppResult};
use crate::state::{AppState, CurrentUser};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/maintenance/monitors", get(list_monitors).post(create_monitor))
        .route("/maintenance/monitors/{id}/end", post(end_monitor))
        .route("/maintenance/coverage", get(coverage))
        .route("/maintenance/templates", get(list_templates).post(create_template))
        .route("/maintenance/templates/{id}/publish", post(publish_template))
        .route("/maintenance/schedules", get(list_schedules).post(create_schedule))
        .route("/maintenance/schedules/{id}/end", post(end_schedule))
        .route("/maintenance/occurrences", get(list_occurrences))
        .route("/maintenance/occurrences/generate", post(generate))
        .route("/maintenance/occurrences/{id}/except", post(except_occurrence))
        .route("/maintenance/forms", get(list_forms))
        .route("/maintenance/forms/issue", post(issue_forms))
        .route("/maintenance/forms/{id}/print", get(print_form))
        .route("/maintenance/forms/{id}/reprint", post(reprint_form))
        .route("/maintenance/forms/{id}/return", post(return_form))
        .route("/maintenance/forms/{id}/void", post(void_form))
        .route("/maintenance/forms/{id}/missing", post(missing_form))
        .route("/maintenance/forms/{id}/events", get(form_events))
}

pub(crate) const READERS: &[Permission] = &[
    Permission::ViewMaintenance,
    Permission::AssignMonitors,
    Permission::ManageInspectionTemplates,
    Permission::IssueForms,
    Permission::EncodeInspections,
    Permission::ReviewInspections,
    Permission::ManageIssues,
    Permission::AssignWork,
    Permission::LogWork,
    Permission::VerifyWork,
    Permission::ManagePlans,
    Permission::RecordReadings,
];

// ------------------------------------------------------------------ monitors

#[derive(Deserialize, Default)]
struct OnDay {
    on: Option<NaiveDate>,
}

async fn list_monitors(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<MonitorAssignment>>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let all: Vec<MonitorAssignment> =
        rows(&state.db, "SELECT to_jsonb(x) AS j FROM maint_monitor_assignments x ORDER BY effective_from DESC, created_at DESC", vec![]).await?;
    Ok(Json(all.into_iter().filter(|m| scope.sees(m.area_id)).collect()))
}

/// Primary monitors cover their level only: a zone monitor a top-level zone, a
/// sub-zone monitor something inside a zone. Backups may cover either.
async fn create_monitor(State(state): State<AppState>, user: CurrentUser, Json(mut m): Json<MonitorAssignment>) -> AppResult<Json<MonitorAssignment>> {
    need(&user, Permission::AssignMonitors)?;
    let scope = Scope::load(&state.db, &user).await?;
    let area = scope.writable(m.area_id)?;
    match m.role {
        MonitorRole::ZoneMonitor if area.parent_id.is_some() => return Err(AppError::bad("A zone monitor covers a whole zone: pick the zone, not a sub-zone.")),
        MonitorRole::SubZoneMonitor if area.parent_id.is_none() => return Err(AppError::bad("A sub-zone monitor covers a sub-zone: pick one inside a zone.")),
        _ => {}
    }
    if !exists(&state.db, "workers", m.worker_id).await? {
        return Err(AppError::bad("Pick the monitor from Personnel."));
    }
    if m.effective_to.is_some_and(|end| end < m.effective_from) {
        return Err(AppError::bad("The end date can't be before the start date."));
    }
    let txn = state.db.begin().await?;
    // Serialize assignment changes so two people can't book the same slot at once.
    txn.execute_unprepared("LOCK TABLE maint_monitor_assignments IN SHARE ROW EXCLUSIVE MODE").await?;
    if m.role.is_primary() {
        let same: Vec<MonitorAssignment> = rows(
            &txn,
            "SELECT to_jsonb(x) AS j FROM maint_monitor_assignments x WHERE area_id = $1 AND role = $2",
            vec![m.area_id.into(), m.role.as_str().into()],
        )
        .await?;
        if let Some(o) = same.iter().find(|o| o.overlaps(&m)) {
            return Err(AppError::Conflict(format!(
                "{} already has a {} from {}{}. End that assignment first (history is kept).",
                scope.label(m.area_id),
                m.role.label().to_lowercase(),
                o.effective_from,
                o.effective_to.map(|d| format!(" to {d}")).unwrap_or_default()
            )));
        }
    }
    m.id = Uuid::new_v4();
    m.coverage = m.coverage.trim().into();
    m.notes = m.notes.trim().into();
    m.ended_reason.clear();
    m.created_by = Some(user.0.id);
    m.approved_by = Some(user.0.id);
    m.created_at = Utc::now();
    insert(&txn, "maint_monitor_assignments", &m).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(m))
}

#[derive(Deserialize)]
struct EndRequest {
    effective_to: NaiveDate,
    #[serde(default)]
    reason: String,
}

async fn end_monitor(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<EndRequest>) -> AppResult<Json<MonitorAssignment>> {
    need(&user, Permission::AssignMonitors)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let mut m: MonitorAssignment = row(&txn, "SELECT to_jsonb(x) AS j FROM maint_monitor_assignments x WHERE id = $1 FOR UPDATE", vec![id.into()])
        .await?
        .filter(|m: &MonitorAssignment| scope.sees(m.area_id))
        .ok_or_else(|| AppError::not_found("monitor assignment"))?;
    if !m.ended_reason.is_empty() {
        return Err(AppError::bad("This assignment has already ended; its history isn't rewritten."));
    }
    if let Some(planned) = m.effective_to {
        if req.effective_to > planned {
            return Err(AppError::bad(format!("Ending can only bring the end forward (it ends on {planned}). Add a new assignment to extend it.")));
        }
    }
    if req.effective_to < m.effective_from {
        return Err(AppError::bad("The end date can't be before the start date."));
    }
    if req.reason.trim().is_empty() {
        return Err(AppError::bad("Say why the assignment ends (it stays in the history)."));
    }
    m.effective_to = Some(req.effective_to);
    m.ended_reason = req.reason.trim().into();
    update(&txn, "maint_monitor_assignments", &m, None).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(m))
}

/// The primary monitor for an area on a day: its own sub-zone or zone monitor.
pub(super) fn primary_on(all: &[MonitorAssignment], area: Uuid, day: NaiveDate) -> Vec<&MonitorAssignment> {
    all.iter().filter(|m| m.area_id == area && m.role.is_primary() && m.active_on(day)).collect()
}

/// Every live zone and sub-zone with its monitors on a day, flagging gaps and overlaps.
async fn coverage(State(state): State<AppState>, user: CurrentUser, Query(q): Query<OnDay>) -> AppResult<Json<Vec<CoverageRow>>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let day = q.on.unwrap_or_else(today);
    let all: Vec<MonitorAssignment> = rows(&state.db, "SELECT to_jsonb(x) AS j FROM maint_monitor_assignments x", vec![]).await?;
    let mut out = vec![];
    for a in scope.areas.iter().filter(|a| scope.sees(a.id) && crate::services::workforce_zones::active(&scope.areas, a.id)) {
        let primaries = primary_on(&all, a.id, day);
        let backups: Vec<MonitorAssignment> = all.iter().filter(|m| m.area_id == a.id && m.role == MonitorRole::BackupMonitor && m.active_on(day)).cloned().collect();
        out.push(CoverageRow {
            area_id: a.id,
            area_label: scope.label(a.id),
            depth: scope.depth(a.id),
            primary: primaries.first().map(|m| (*m).clone()),
            backups,
            gap: primaries.is_empty(),
            overlap: primaries.len() > 1,
        });
    }
    out.sort_by(|x, y| x.area_label.cmp(&y.area_label));
    Ok(Json(out))
}

// ------------------------------------------------------------------ templates

/// The proposed SM-F01 checklist, waiting as a draft until management publishes it.
async fn ensure_templates(db: &impl ConnectionTrait) -> AppResult<()> {
    if count(db, "SELECT count(*) AS n FROM maint_templates", vec![]).await? > 0 {
        return Ok(());
    }
    let t = ChecklistTemplate {
        id: Uuid::new_v4(),
        slug: "sm-f01-daily".into(),
        form_code: "SM-F01".into(),
        name: "Daily Sub-Zone Inspection (proposed checklist, for approval)".into(),
        version: 1,
        status: TemplateStatus::Draft,
        items: SM_F01_PROPOSED.iter().map(|l| TemplateItem { key: item_key(l), label: l.to_string(), technical_only: false }).collect(),
        created_at: Utc::now(),
        created_by: None,
        published_at: None,
        published_by: None,
    };
    let j = serde_json::to_value(&t).map_err(super::internal)?;
    let made = db.execute(st("INSERT INTO maint_templates SELECT * FROM jsonb_populate_record(NULL::maint_templates, $1) ON CONFLICT (slug, version) DO NOTHING", vec![j.clone().into()])).await?.rows_affected();
    if made > 0 { super::classification::register(db, "maint_templates", &j).await?; }
    Ok(())
}

async fn list_templates(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<ChecklistTemplate>>> {
    need_any(&user, READERS)?;
    ensure_templates(&state.db).await?;
    Ok(Json(rows(&state.db, "SELECT to_jsonb(x) AS j FROM maint_templates x ORDER BY form_code, slug, version DESC", vec![]).await?))
}

#[derive(Deserialize)]
struct NewTemplate {
    slug: String,
    form_code: String,
    name: String,
    items: Vec<TemplateItem>,
}

/// A new draft version of a checklist (or the first version of a new one).
async fn create_template(State(state): State<AppState>, user: CurrentUser, Json(req): Json<NewTemplate>) -> AppResult<Json<ChecklistTemplate>> {
    need(&user, Permission::ManageInspectionTemplates)?;
    let slug = item_key(&req.slug);
    let form_code = req.form_code.trim().to_uppercase();
    if slug.is_empty() || req.name.trim().is_empty() || form_code.is_empty() {
        return Err(AppError::bad("A checklist needs a name, a short code and its paper form code (e.g. SM-F01)."));
    }
    if !form_code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') || form_code.len() > 12 {
        return Err(AppError::bad("The form code uses letters, digits and dashes (e.g. SM-F01)."));
    }
    let mut items: Vec<TemplateItem> = req.items.into_iter().filter(|i| !i.label.trim().is_empty()).collect();
    if items.is_empty() {
        return Err(AppError::bad("Add at least one checklist item."));
    }
    for i in items.iter_mut() {
        i.label = i.label.trim().into();
        if i.key.trim().is_empty() {
            i.key = item_key(&i.label);
        }
    }
    if items.iter().map(|i| i.key.as_str()).collect::<HashSet<_>>().len() != items.len() {
        return Err(AppError::bad("Two items have the same name."));
    }
    let txn = state.db.begin().await?;
    if count(&txn, "SELECT count(*) AS n FROM maint_templates WHERE slug = $1 AND status = 'Draft'", vec![slug.clone().into()]).await? > 0 {
        return Err(AppError::Conflict("There is already a draft of this checklist. Publish it first.".into()));
    }
    let next = count(&txn, "SELECT COALESCE(max(version), 0)::bigint AS n FROM maint_templates WHERE slug = $1", vec![slug.clone().into()]).await? + 1;
    let t = ChecklistTemplate {
        id: Uuid::new_v4(),
        slug,
        form_code,
        name: req.name.trim().into(),
        version: next as i32,
        status: TemplateStatus::Draft,
        items,
        created_at: Utc::now(),
        created_by: Some(user.0.id),
        published_at: None,
        published_by: None,
    };
    insert(&txn, "maint_templates", &t).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(t))
}

/// Publishing freezes a version and retires the one before; forms already issued
/// keep the version they were printed with.
async fn publish_template(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<ChecklistTemplate>> {
    need(&user, Permission::ManageInspectionTemplates)?;
    let txn = state.db.begin().await?;
    let mut t: ChecklistTemplate = row(&txn, "SELECT to_jsonb(x) AS j FROM maint_templates x WHERE id = $1 FOR UPDATE", vec![id.into()])
        .await?
        .ok_or_else(|| AppError::not_found("checklist"))?;
    if t.status != TemplateStatus::Draft {
        return Err(AppError::bad("Only a draft can be published; published versions never change."));
    }
    txn.execute(st("UPDATE maint_templates SET status = 'Retired' WHERE slug = $1 AND status = 'Published'", vec![t.slug.clone().into()])).await?;
    t.status = TemplateStatus::Published;
    t.published_at = Some(Utc::now());
    t.published_by = Some(user.0.id);
    update(&txn, "maint_templates", &t, None).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(t))
}

async fn published(db: &impl ConnectionTrait, slug: &str) -> AppResult<Option<ChecklistTemplate>> {
    row(db, "SELECT to_jsonb(x) AS j FROM maint_templates x WHERE slug = $1 AND status = 'Published'", vec![slug.into()]).await
}

// ------------------------------------------------------------------ schedules

async fn list_schedules(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<InspectionSchedule>>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let all: Vec<InspectionSchedule> = rows(&state.db, "SELECT to_jsonb(x) AS j FROM maint_schedules x ORDER BY created_at DESC", vec![]).await?;
    Ok(Json(all.into_iter().filter(|s| scope.sees(s.area_id)).collect()))
}

async fn create_schedule(State(state): State<AppState>, user: CurrentUser, Json(mut s): Json<InspectionSchedule>) -> AppResult<Json<InspectionSchedule>> {
    need(&user, Permission::ManageInspectionTemplates)?;
    let scope = Scope::load(&state.db, &user).await?;
    scope.writable(s.area_id)?;
    if published(&state.db, &s.template_slug).await?.is_none() {
        return Err(AppError::bad("Publish the checklist before scheduling it."));
    }
    if !valid_hhmm(&s.due_time) {
        return Err(AppError::bad("The due time is HH:MM, e.g. 16:55."));
    }
    match s.frequency {
        Frequency::Weekly if !s.weekday.is_some_and(|w| (0..=6).contains(&w)) => return Err(AppError::bad("Pick the weekday for a weekly inspection.")),
        Frequency::Daily => s.weekday = None,
        _ => {}
    }
    if let Some(w) = s.assignee_worker_id {
        if !exists(&state.db, "workers", w).await? {
            return Err(AppError::bad("Pick the inspector from Personnel."));
        }
    }
    s.id = Uuid::new_v4();
    s.ended_on = None;
    s.created_by = Some(user.0.id);
    s.created_at = Utc::now();
    insert(&state.db, "maint_schedules", &s).await?;
    notify(&state).await;
    Ok(Json(s))
}

#[derive(Deserialize)]
struct EndSchedule {
    ended_on: NaiveDate,
}

/// Ends a schedule going forward. Upcoming inspections after the end that never
/// went out are kept and marked Excepted; issued ones are untouched, and past
/// ones that were missed stay missed (an end date in the past doesn't hide them).
async fn end_schedule(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<EndSchedule>) -> AppResult<Json<InspectionSchedule>> {
    need(&user, Permission::ManageInspectionTemplates)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let mut s: InspectionSchedule = row(&txn, "SELECT to_jsonb(x) AS j FROM maint_schedules x WHERE id = $1 FOR UPDATE", vec![id.into()])
        .await?
        .filter(|s: &InspectionSchedule| scope.sees(s.area_id))
        .ok_or_else(|| AppError::not_found("inspection schedule"))?;
    if req.ended_on < s.starts_on {
        return Err(AppError::bad("A schedule can't end before it starts."));
    }
    s.ended_on = Some(req.ended_on);
    update(&txn, "maint_schedules", &s, None).await?;
    txn.execute(st(
        "UPDATE maint_occurrences SET status = 'Excepted', reason = 'Schedule ended' WHERE schedule_id = $1 AND due_on > $2::date AND due_on >= $3::date AND status = 'Scheduled'",
        vec![id.into(), req.ended_on.to_string().into(), today().to_string().into()],
    ))
    .await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(s))
}

// ------------------------------------------------------------------ occurrences

#[derive(Deserialize)]
struct Range {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
}

async fn list_occurrences(State(state): State<AppState>, user: CurrentUser, Query(q): Query<Range>) -> AppResult<Json<Vec<Occurrence>>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let from = q.from.unwrap_or_else(|| today() - Duration::days(7));
    let to = q.to.unwrap_or_else(|| today() + Duration::days(7));
    let all: Vec<Occurrence> = rows(
        &state.db,
        "SELECT to_jsonb(x) AS j FROM maint_occurrences x WHERE due_on BETWEEN $1::date AND $2::date ORDER BY due_on, due_time",
        vec![from.to_string().into(), to.to_string().into()],
    )
    .await?;
    Ok(Json(all.into_iter().filter(|o| scope.sees(o.area_id)).collect()))
}

/// Who inspects an area on a day: the schedule's own inspector, else the area's
/// primary monitor, else the primary of the zone it sits in, else a backup.
fn inspector(all: &[MonitorAssignment], scope: &Scope, s: &InspectionSchedule, day: NaiveDate) -> Option<Uuid> {
    if s.assignee_worker_id.is_some() {
        return s.assignee_worker_id;
    }
    let mut area = Some(s.area_id);
    while let Some(a) = area {
        if let Some(m) = primary_on(all, a, day).first() {
            return Some(m.worker_id);
        }
        area = scope.parent(a);
    }
    all.iter().find(|m| m.area_id == s.area_id && m.role == MonitorRole::BackupMonitor && m.active_on(day)).map(|m| m.worker_id)
}

/// Creates the occurrences of every active schedule in a period, exactly once
/// each (the occurrence key is unique), with the checklist version in force.
async fn generate(State(state): State<AppState>, user: CurrentUser, Json(req): Json<Range>) -> AppResult<Json<Value>> {
    need(&user, Permission::IssueForms)?;
    let scope = Scope::load(&state.db, &user).await?;
    let from = req.from.unwrap_or_else(today);
    let to = req.to.unwrap_or(from + Duration::days(6));
    if to < from || (to - from).num_days() > 31 {
        return Err(AppError::bad("Generate up to a month at a time."));
    }
    let txn = state.db.begin().await?;
    let result = generate_period(&txn, &scope, from, to).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(result))
}

/// The same idempotent generator used by the paper-form screen and automation.
/// A published version is snapshotted on first creation; rerunning never
/// changes an existing round, its inspector, its checklist or its serial.
async fn generate_period(db: &impl ConnectionTrait, scope: &Scope, from: NaiveDate, to: NaiveDate) -> AppResult<Value> {
    // A fixed order: two overlapping runs (start-up, the sweep, Generate) then wait on each other instead of deadlocking.
    let schedules: Vec<InspectionSchedule> = rows(db, "SELECT to_jsonb(x) AS j FROM maint_schedules x ORDER BY id", vec![]).await?;
    let monitors: Vec<MonitorAssignment> = rows(db, "SELECT to_jsonb(x) AS j FROM maint_monitor_assignments x", vec![]).await?;
    let templates: HashMap<String, ChecklistTemplate> = rows::<ChecklistTemplate>(db, "SELECT to_jsonb(x) AS j FROM maint_templates x WHERE status = 'Published'", vec![]).await?.into_iter().map(|t| (t.slug.clone(), t)).collect();
    let (mut created, mut unassigned) = (0u64, 0u64);
    let mut unpublished = vec![];
    for s in schedules.iter().filter(|s| scope.sees(s.area_id) && crate::services::workforce_zones::active(&scope.areas, s.area_id)) {
        let Some(t) = templates.get(&s.template_slug) else {
            unpublished.push(s.template_slug.clone());
            continue;
        };
        for day in s.due_dates(from, to) {
            let who = inspector(&monitors, scope, s, day);
            let o = Occurrence {
                id: Uuid::new_v4(),
                schedule_id: s.id,
                occurrence_key: s.occurrence_key(day),
                area_id: s.area_id,
                template_id: t.id,
                due_on: day,
                due_time: s.due_time.clone(),
                assignee_worker_id: who,
                status: OccurrenceStatus::Scheduled,
                reason: String::new(),
                created_at: Utc::now(),
            };
            let j = serde_json::to_value(&o).map_err(super::internal)?;
            let n = db.execute(st(
                "INSERT INTO maint_occurrences SELECT * FROM jsonb_populate_record(NULL::maint_occurrences, $1) ON CONFLICT (occurrence_key) DO NOTHING",
                vec![j.clone().into()],
            )).await?.rows_affected();
            created += n;
            if n > 0 { super::classification::register(db, "maint_occurrences", &j).await?; }
            if n > 0 && who.is_none() {
                unassigned += 1;
            }
        }
    }
    unpublished.sort();
    unpublished.dedup();
    Ok(json!({ "created": created, "unassigned": unassigned, "skipped_unpublished": unpublished, "from": from, "to": to }))
}

/// D-57: the automatic window, as preventive tasks use: back to the earliest
/// schedule start but never more than 31 days, and the coming week.
fn catch_up_window(first: NaiveDate, today: NaiveDate) -> (NaiveDate, NaiveDate) {
    (first.max(today - Duration::days(31)), today + Duration::days(6))
}

/// Catches up the scheduled days of the last month at most, then plans the
/// coming week. Unpublished checklists and archived zones never produce rounds.
pub async fn generate_scheduled(state: &AppState) -> AppResult<u64> {
    let txn = state.db.begin().await?;
    let created = scheduled_rounds(&txn).await?;
    txn.commit().await?;
    if created > 0 { notify(state).await; }
    Ok(created)
}

async fn scheduled_rounds(db: &impl ConnectionTrait) -> AppResult<u64> {
    let first = db.query_one(st("SELECT min(starts_on)::text AS first FROM maint_schedules", vec![])).await?;
    let Some(first) = first.and_then(|r| r.try_get::<Option<String>>("", "first").ok().flatten()).and_then(|s| s.parse::<NaiveDate>().ok()) else { return Ok(0) };
    let (from, to) = catch_up_window(first, today());
    let scope = Scope { areas: crate::services::all_areas(db).await?, allowed: None };
    Ok(generate_period(db, &scope, from, to).await?["created"].as_u64().unwrap_or(0))
}

#[cfg(test)]
mod scheduling_tests {
    use super::*;

    #[tokio::test]
    async fn scheduled_rounds_catch_up_once_and_keep_existing_exceptions() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let (map, area, archived, template, draft, schedule) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let (slug, draft_slug) = (format!("published-{template}"), format!("draft-{draft}"));
        let from = today() - Duration::days(3);
        let to = today() + Duration::days(6);
        txn.execute_unprepared(&format!(
            "INSERT INTO base_map_versions (id, version_name, orthographic_image_url) VALUES ('{map}', 'Inspection test', '');
             INSERT INTO spatial_areas (id, base_map_id, name, zone_class, is_archived) VALUES ('{area}', '{map}', 'Live test zone', 'Recreational', false), ('{archived}', '{map}', 'Archived test zone', 'Recreational', true);
             INSERT INTO maint_templates (id, slug, form_code, name, version, status) VALUES ('{template}', '{slug}', 'SM-F01', 'Published', 1, 'Published'), ('{draft}', '{draft_slug}', 'SM-F01', 'Draft', 1, 'Draft');
             INSERT INTO maint_schedules (id, template_slug, area_id, frequency, due_time, starts_on) VALUES
               ('{schedule}', '{slug}', '{area}', 'Daily', '16:55', '{from}'),
               (gen_random_uuid(), '{draft_slug}', '{area}', 'Daily', '16:55', '{from}'),
               (gen_random_uuid(), '{slug}', '{archived}', 'Daily', '16:55', '{from}');
             INSERT INTO maint_occurrences (id, schedule_id, occurrence_key, area_id, template_id, due_on, due_time, status, reason)
               VALUES (gen_random_uuid(), '{schedule}', '{schedule}:{from}', '{area}', '{template}', '{from}', '16:55', 'Excepted', 'Restricted access');"
        )).await.unwrap();
        let scope = Scope { areas: crate::services::all_areas(&txn).await.unwrap(), allowed: Some([area, archived].into()) };
        let result = generate_period(&txn, &scope, from, to).await.unwrap();
        assert_eq!(result["created"], 9);
        assert_eq!(result["unassigned"], 9);
        assert_eq!(result["skipped_unpublished"], json!([draft_slug]));
        assert_eq!(generate_period(&txn, &scope, from, to).await.unwrap()["created"], 0);
        // The sweep: a two-month-old schedule back-fills one month, and nothing existing changes.
        let old = Uuid::new_v4();
        txn.execute_unprepared(&format!(
            "INSERT INTO maint_schedules (id, template_slug, area_id, frequency, due_time, starts_on) VALUES ('{old}', '{slug}', '{area}', 'Daily', '16:55', '{}')",
            today() - Duration::days(61)
        )).await.unwrap();
        assert!(scheduled_rounds(&txn).await.unwrap() >= 38);
        let back: Vec<Occurrence> = rows(&txn, "SELECT to_jsonb(x) AS j FROM maint_occurrences x WHERE schedule_id = $1 ORDER BY due_on", vec![old.into()]).await.unwrap();
        assert_eq!(back.len(), 38, "31 days back, today and the coming week");
        assert_eq!(back[0].due_on, today() - Duration::days(31));
        assert_eq!(scheduled_rounds(&txn).await.unwrap(), 0, "the next sweep creates nothing");
        let rounds: Vec<Occurrence> = rows(&txn, "SELECT to_jsonb(x) AS j FROM maint_occurrences x WHERE schedule_id = $1 ORDER BY due_on", vec![schedule.into()]).await.unwrap();
        assert_eq!(rounds.len(), 10);
        assert_eq!(rounds[0].status, OccurrenceStatus::Excepted);
        assert_eq!(rounds[0].reason, "Restricted access");
        assert!(rounds.iter().all(|r| r.template_id == template));
        txn.rollback().await.unwrap();
    }

    #[test]
    fn catch_up_reaches_back_31_days_at_most() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 6).unwrap();
        let week = today + Duration::days(6);
        assert_eq!(catch_up_window(today - Duration::days(3), today), (today - Duration::days(3), week));
        assert_eq!(catch_up_window(today - Duration::days(61), today), (today - Duration::days(31), week), "a two-month-old schedule back-fills one month");
        assert_eq!(catch_up_window(NaiveDate::from_ymd_opt(2002, 1, 1).unwrap(), today), (today - Duration::days(31), week), "a mistyped year too");
    }
}

#[derive(Deserialize)]
struct ReasonOnly {
    reason: String,
}

/// Not applicable that day (holiday, restricted access): kept, with the reason.
async fn except_occurrence(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ReasonOnly>) -> AppResult<Json<Occurrence>> {
    need(&user, Permission::IssueForms)?;
    let scope = Scope::load(&state.db, &user).await?;
    if req.reason.trim().is_empty() {
        return Err(AppError::bad("Say why this inspection doesn't apply."));
    }
    let txn = state.db.begin().await?;
    let mut o: Occurrence = row(&txn, "SELECT to_jsonb(x) AS j FROM maint_occurrences x WHERE id = $1 FOR UPDATE", vec![id.into()])
        .await?
        .filter(|o: &Occurrence| scope.sees(o.area_id))
        .ok_or_else(|| AppError::not_found("inspection"))?;
    if o.status != OccurrenceStatus::Scheduled {
        return Err(AppError::bad("Only an inspection with no form out can be excepted."));
    }
    o.status = OccurrenceStatus::Excepted;
    o.reason = req.reason.trim().into();
    update(&txn, "maint_occurrences", &o, None).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(o))
}

// ------------------------------------------------------------------ paper forms

#[derive(Deserialize, Default)]
struct FormQuery {
    status: Option<FormStatus>,
}

/// The status and the person's zones apply before the cap, so a status
/// (Missing, Returned) lists its forms however old they are.
async fn form_rows(db: &impl ConnectionTrait, scope: &Scope, status: Option<FormStatus>) -> AppResult<Vec<FormRow>> {
    let forms: Vec<PaperForm> = rows(
        db,
        "SELECT to_jsonb(x) AS j FROM maint_forms x WHERE ($1::text IS NULL OR x.status = $1) \
         AND ($2::jsonb IS NULL OR x.area_id IN (SELECT jsonb_array_elements_text($2::jsonb)::uuid)) ORDER BY issued_at DESC, serial DESC LIMIT 2000",
        vec![text_of(status), scope.sql()],
    )
    .await?;
    let versions: std::collections::HashMap<Uuid, i32> = rows::<ChecklistTemplate>(db, "SELECT to_jsonb(x) AS j FROM maint_templates x", vec![])
        .await?
        .into_iter()
        .map(|t| (t.id, t.version))
        .collect();
    Ok(forms.into_iter().map(|f| FormRow { area_label: scope.label(f.area_id), template_version: *versions.get(&f.template_id).unwrap_or(&0), form: f }).collect())
}

async fn list_forms(State(state): State<AppState>, user: CurrentUser, Query(q): Query<FormQuery>) -> AppResult<Json<Vec<FormRow>>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    Ok(Json(form_rows(&state.db, &scope, q.status).await?))
}

async fn form_event(db: &impl ConnectionTrait, form: Uuid, kind: &str, reason: &str, actor: Uuid) -> AppResult<()> {
    let e = FormEvent { id: Uuid::new_v4(), form_id: form, kind: kind.into(), reason: reason.trim().into(), actor: Some(actor), at: Utc::now() };
    insert(db, "maint_form_events", &e).await
}

async fn form_print(db: &impl ConnectionTrait, scope: &Scope, f: PaperForm) -> AppResult<FormPrint> {
    let template: ChecklistTemplate =
        row(db, "SELECT to_jsonb(x) AS j FROM maint_templates x WHERE id = $1", vec![f.template_id.into()]).await?.ok_or_else(|| AppError::not_found("checklist"))?;
    let due_time = match f.occurrence_id {
        Some(o) => row::<Occurrence>(db, "SELECT to_jsonb(x) AS j FROM maint_occurrences x WHERE id = $1", vec![o.into()]).await?.map(|o| o.due_time).unwrap_or_default(),
        None => String::new(),
    };
    Ok(FormPrint { area_label: scope.label(f.area_id), form: f, template, due_time })
}

#[derive(Deserialize)]
struct IssueRequest {
    /// Scheduled inspections to issue forms for.
    #[serde(default)]
    occurrence_ids: Vec<Uuid>,
}

/// Issues one numbered form per scheduled inspection, in one transaction: the
/// serials come from a counter that only ever goes up, so none is ever reused.
async fn issue_forms(State(state): State<AppState>, user: CurrentUser, Json(req): Json<IssueRequest>) -> AppResult<Json<Vec<FormPrint>>> {
    need(&user, Permission::IssueForms)?;
    if req.occurrence_ids.is_empty() || req.occurrence_ids.len() > 200 {
        return Err(AppError::bad("Pick between 1 and 200 inspections to issue."));
    }
    let scope = Scope::load(&state.db, &user).await?;
    let monitors: Vec<MonitorAssignment> = rows(&state.db, "SELECT to_jsonb(x) AS j FROM maint_monitor_assignments x", vec![]).await?;
    let txn = state.db.begin().await?;
    let mut out = vec![];
    for id in &req.occurrence_ids {
        let mut o: Occurrence = row(&txn, "SELECT to_jsonb(x) AS j FROM maint_occurrences x WHERE id = $1 FOR UPDATE", vec![(*id).into()])
            .await?
            .filter(|o: &Occurrence| scope.sees(o.area_id))
            .ok_or_else(|| AppError::not_found("inspection"))?;
        if o.status != OccurrenceStatus::Scheduled {
            return Err(AppError::Conflict(format!("The inspection due {} already has a form ({}).", o.due_on, o.status.label())));
        }
        scope.writable(o.area_id)?;
        if o.assignee_worker_id.is_none() {
            // Planned before anyone monitored the area: use whoever does now.
            let s: Option<InspectionSchedule> = row(&txn, "SELECT to_jsonb(x) AS j FROM maint_schedules x WHERE id = $1", vec![o.schedule_id.into()]).await?;
            o.assignee_worker_id = s.and_then(|s| inspector(&monitors, &scope, &s, o.due_on));
        }
        let t: ChecklistTemplate =
            row(&txn, "SELECT to_jsonb(x) AS j FROM maint_templates x WHERE id = $1", vec![o.template_id.into()]).await?.ok_or_else(|| AppError::not_found("checklist"))?;
        let year = Utc::now().with_timezone(&chrono::Local).year();
        let seq = next_seq(&txn, "maint_serials", &format!("{}-{year}", t.form_code)).await?;
        let now = Utc::now();
        let f = PaperForm {
            id: Uuid::new_v4(),
            serial: form_serial(&t.form_code, year, seq),
            form_code: t.form_code.clone(),
            template_id: t.id,
            occurrence_id: Some(o.id),
            area_id: o.area_id,
            assignee_worker_id: o.assignee_worker_id,
            due_on: Some(o.due_on),
            status: FormStatus::Issued,
            issued_at: now,
            issued_by: Some(user.0.id),
            returned_at: None,
            received_by: String::new(),
            reason: String::new(),
            print_count: 1,
            last_printed_at: Some(now),
        };
        insert(&txn, "maint_forms", &f).await?;
        form_event(&txn, f.id, "issued", "", user.0.id).await?;
        o.status = OccurrenceStatus::Issued;
        update(&txn, "maint_occurrences", &o, None).await?;
        out.push(FormPrint { area_label: scope.label(f.area_id), due_time: o.due_time.clone(), form: f, template: t });
    }
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

async fn form_for(db: &impl ConnectionTrait, scope: &Scope, id: Uuid, lock: bool) -> AppResult<PaperForm> {
    let sql = if lock { "SELECT to_jsonb(x) AS j FROM maint_forms x WHERE id = $1 FOR UPDATE" } else { "SELECT to_jsonb(x) AS j FROM maint_forms x WHERE id = $1" };
    row::<PaperForm>(db, sql, vec![id.into()]).await?.filter(|f| scope.sees(f.area_id)).ok_or_else(|| AppError::not_found("form"))
}

async fn print_form(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<FormPrint>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let f = form_for(&state.db, &scope, id, false).await?;
    Ok(Json(form_print(&state.db, &scope, f).await?))
}

/// Another copy of the same serial (lost or damaged paper); every reprint is logged.
async fn reprint_form(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ReasonOnly>) -> AppResult<Json<FormPrint>> {
    need(&user, Permission::IssueForms)?;
    let scope = Scope::load(&state.db, &user).await?;
    if req.reason.trim().is_empty() {
        return Err(AppError::bad("Say why it is reprinted (kept in the register)."));
    }
    let txn = state.db.begin().await?;
    let mut f = form_for(&txn, &scope, id, true).await?;
    if f.status != FormStatus::Issued {
        return Err(AppError::bad("Only a form that is still out can be reprinted. Issue a new one instead."));
    }
    f.print_count += 1;
    f.last_printed_at = Some(Utc::now());
    update(&txn, "maint_forms", &f, None).await?;
    form_event(&txn, f.id, "reprinted", &req.reason, user.0.id).await?;
    let p = form_print(&txn, &scope, f).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(p))
}

#[derive(Deserialize)]
struct ReturnRequest {
    #[serde(default)]
    returned_at: Option<DateTime<Utc>>,
    received_by: String,
}

/// The paper came back to the office. A late return keeps its real time.
async fn return_form(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ReturnRequest>) -> AppResult<Json<PaperForm>> {
    need(&user, Permission::IssueForms)?;
    let scope = Scope::load(&state.db, &user).await?;
    if req.received_by.trim().is_empty() {
        return Err(AppError::bad("Who received it at the office?"));
    }
    let at = req.returned_at.unwrap_or_else(Utc::now);
    if at > Utc::now() + Duration::minutes(5) {
        return Err(AppError::bad("The return time can't be in the future."));
    }
    let txn = state.db.begin().await?;
    let mut f = form_for(&txn, &scope, id, true).await?;
    if !matches!(f.status, FormStatus::Issued | FormStatus::Missing) {
        return Err(AppError::bad(format!("This form is {}; it can't be returned.", f.status.label().to_lowercase())));
    }
    if at < f.issued_at - Duration::minutes(5) {
        return Err(AppError::bad("It can't come back before it was issued."));
    }
    let was_missing = f.status == FormStatus::Missing;
    f.status = FormStatus::Returned;
    f.returned_at = Some(at);
    f.received_by = req.received_by.trim().into();
    update(&txn, "maint_forms", &f, None).await?;
    let late = f.due_on.is_some_and(|d| at.with_timezone(&chrono::Local).date_naive() > d);
    let note = match (was_missing, late) {
        (true, _) => "found after being marked missing",
        (false, true) => "late",
        _ => "",
    };
    form_event(&txn, f.id, "returned", note, user.0.id).await?;
    if let Some(o) = f.occurrence_id {
        txn.execute(st("UPDATE maint_occurrences SET status = 'Returned' WHERE id = $1", vec![o.into()])).await?;
    }
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(f))
}

/// Cancels a form (spoiled, wrong zone). Its serial is never reused; the
/// inspection goes back to Scheduled so a new form can be issued.
async fn void_form(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ReasonOnly>) -> AppResult<Json<PaperForm>> {
    need(&user, Permission::IssueForms)?;
    let scope = Scope::load(&state.db, &user).await?;
    if req.reason.trim().is_empty() {
        return Err(AppError::bad("Say why the form is void."));
    }
    let txn = state.db.begin().await?;
    let mut f = form_for(&txn, &scope, id, true).await?;
    if f.status != FormStatus::Issued {
        return Err(AppError::bad("Only a form that is still out can be voided."));
    }
    f.status = FormStatus::Void;
    f.reason = req.reason.trim().into();
    update(&txn, "maint_forms", &f, None).await?;
    form_event(&txn, f.id, "voided", &req.reason, user.0.id).await?;
    if let Some(o) = f.occurrence_id {
        txn.execute(st("UPDATE maint_occurrences SET status = 'Scheduled' WHERE id = $1", vec![o.into()])).await?;
    }
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(f))
}

/// Due and not back: kept on file as missing (it can still be returned later).
async fn missing_form(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ReasonOnly>) -> AppResult<Json<PaperForm>> {
    need(&user, Permission::IssueForms)?;
    let scope = Scope::load(&state.db, &user).await?;
    if req.reason.trim().is_empty() {
        return Err(AppError::bad("Say what was done to find it."));
    }
    let txn = state.db.begin().await?;
    let mut f = form_for(&txn, &scope, id, true).await?;
    if f.status != FormStatus::Issued {
        return Err(AppError::bad("Only a form that is still out can be marked missing."));
    }
    f.status = FormStatus::Missing;
    f.reason = req.reason.trim().into();
    update(&txn, "maint_forms", &f, None).await?;
    form_event(&txn, f.id, "missing", &req.reason, user.0.id).await?;
    if let Some(o) = f.occurrence_id {
        txn.execute(st("UPDATE maint_occurrences SET status = 'Missing' WHERE id = $1", vec![o.into()])).await?;
    }
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(f))
}

async fn form_events(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Vec<FormEvent>>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    form_for(&state.db, &scope, id, false).await?;
    Ok(Json(rows(&state.db, "SELECT to_jsonb(x) AS j FROM maint_form_events x WHERE form_id = $1 ORDER BY at", vec![id.into()]).await?))
}
