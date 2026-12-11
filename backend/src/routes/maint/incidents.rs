//! Phase 5: night incidents (SM-F07) and duty turnovers (SM-F12).
//!
//! An incident is tied to the Overnight Duty night it happened in (nights
//! cross midnight) and keeps a snapshot of who was rostered. Responders,
//! dispatch, acknowledgment, arrival, made-safe and closing times, external
//! escalation and actions build an append-only timeline. Access is restricted
//! to people with the incident permissions (not every maintenance reader).
//! The response itself runs through DECT/security/emergency services; the app
//! only records it and never sends rescue instructions.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveTime, Utc};
use sea_orm::{ConnectionTrait, EntityTrait, TransactionTrait};
use serde::Deserialize;
use serde_json::{json, Value};
use shared::incidents::*;
use shared::maintenance::NewConcern;
use shared::{Permission, User, UserRole};
use uuid::Uuid;

use super::concerns::create_concern;
use super::{exists, insert, need, need_any, next_seq, notify, row, rows, st, update, Scope};
use crate::error::{AppError, AppResult};
use crate::services::workforce;
use crate::state::{AppState, CurrentUser};

const READ: &[Permission] = &[Permission::ViewIncidents, Permission::ManageIncidents];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/maintenance/incidents", get(list).post(create))
        .route("/maintenance/incidents/{id}", get(detail))
        .route("/maintenance/incidents/{id}/update", post(update_incident))
        .route("/maintenance/incidents/{id}/concern", post(to_concern))
        .route("/maintenance/duty/roster", get(roster_for))
        .route("/maintenance/turnovers", get(list_turnovers).post(create_turnover))
        .route("/maintenance/turnover-people", get(turnover_people))
        .route("/maintenance/turnovers/{id}/incoming", post(designate_incoming))
        .route("/maintenance/turnovers/{id}/acknowledge", post(acknowledge))
}

/// Proposed morning end of the covered hours (see PROGRESS: coverage to confirm).
fn morning_end() -> NaiveTime {
    NaiveTime::from_hms_opt(6, 0, 0).unwrap_or_default()
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// Who was rostered for a night, read from the existing Overnight Duty records
/// (personnel records are encrypted at rest, so they are read through the
/// workforce service, never filtered in SQL).
pub(crate) async fn roster(db: &impl ConnectionTrait, night: NaiveDate) -> AppResult<Vec<RosterSlot>> {
    let Some(sched) = schedule_for(db, night).await? else {
        return Ok(vec![]);
    };
    let areas: HashMap<String, Value> = workforce::list_records(db, "duty_areas").await?.into_iter().map(|a| (text(&a["id"]), a)).collect();
    let workers: HashMap<String, (Uuid, String)> = workforce::list_people(db)
        .await?
        .iter()
        .map(workforce::ListPerson::worker)
        .filter(|w| !w.a_number.is_empty())
        .map(|w| (w.a_number, (w.id, w.name)))
        .collect();
    Ok(sched["assignments"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|a| {
                    let area_id = text(&a["areaId"]);
                    let area = areas.get(&area_id);
                    let a_number = text(&a["aNumber"]);
                    let w = workers.get(&a_number);
                    RosterSlot {
                        duty_area_name: area.map(|x| text(&x["name"])).unwrap_or_default(),
                        shift_time: area.map(|x| text(&x["shiftTime"])).unwrap_or_default(),
                        duty_area_id: area_id,
                        worker_id: w.map(|x| x.0),
                        name: w.map(|x| x.1.clone()).unwrap_or_default(),
                        a_number,
                    }
                })
                .collect()
        })
        .unwrap_or_default())
}

#[derive(Deserialize)]
struct NightQuery {
    night: Option<NaiveDate>,
    #[serde(default)]
    open: bool,
}

/// A night's duty schedule. The app saves it under the night's date, so that
/// one record is read (and decrypted) first; one saved under another id (an
/// import) is still found by reading them all.
pub(crate) async fn schedule_for(db: &impl ConnectionTrait, night: NaiveDate) -> AppResult<Option<Value>> {
    let day = night.to_string();
    let saved = db.query_one(st("SELECT data FROM workforce_records WHERE collection = 'duty_schedules' AND id = $1", vec![day.clone().into()])).await?;
    if let Some(s) = saved.map(|r| crate::services::vault::open(r.try_get("", "data")?)).transpose()?.filter(|s| text(&s["dateStr"]) == day) {
        return Ok(Some(s));
    }
    Ok(workforce::list_records(db, "duty_schedules").await?.into_iter().find(|s| text(&s["dateStr"]) == day))
}

async fn roster_for(State(state): State<AppState>, user: CurrentUser, Query(q): Query<NightQuery>) -> AppResult<Json<Value>> {
    need_any(&user, READ)?;
    let night = q.night.unwrap_or_else(|| duty_night(Local::now().naive_local()));
    Ok(Json(json!({ "night": night, "slots": roster(&state.db, night).await? })))
}

async fn full(db: &impl ConnectionTrait, scope: &Scope, i: Incident, with_events: bool) -> AppResult<IncidentFull> {
    let responders = db
        .query_all(st("SELECT worker_id FROM maint_incident_responders WHERE incident_id = $1", vec![i.id.into()]))
        .await?
        .into_iter()
        .filter_map(|r| r.try_get::<Uuid>("", "worker_id").ok())
        .collect();
    let events = if with_events { rows(db, "SELECT to_jsonb(x) AS j FROM maint_incident_events x WHERE incident_id = $1 ORDER BY at", vec![i.id.into()]).await? } else { vec![] };
    Ok(IncidentFull { area_label: scope.label(i.area_id), incident: i, responders, events })
}

async fn incident_for(db: &impl ConnectionTrait, scope: &Scope, id: Uuid, lock: bool) -> AppResult<Incident> {
    let sql = if lock { "SELECT to_jsonb(x) AS j FROM maint_incidents x WHERE id = $1 FOR UPDATE" } else { "SELECT to_jsonb(x) AS j FROM maint_incidents x WHERE id = $1" };
    row::<Incident>(db, sql, vec![id.into()]).await?.filter(|i| scope.sees(i.area_id)).ok_or_else(|| AppError::not_found("incident"))
}

async fn event(db: &impl ConnectionTrait, incident: Uuid, kind: &str, detail: Value, note: &str, actor: Uuid) -> AppResult<()> {
    let e = IncidentEvent { id: Uuid::new_v4(), incident_id: incident, kind: kind.into(), detail, note: note.trim().into(), actor: Some(actor), at: Utc::now() };
    insert(db, "maint_incident_events", &e).await
}

fn not_future(t: Option<DateTime<Utc>>, what: &str) -> AppResult<()> {
    if t.is_some_and(|t| t > Utc::now() + Duration::minutes(5)) {
        return Err(AppError::bad(format!("The {what} time can't be in the future.")));
    }
    Ok(())
}

async fn list(State(state): State<AppState>, user: CurrentUser, Query(q): Query<NightQuery>) -> AppResult<Json<Vec<IncidentFull>>> {
    need_any(&user, READ)?;
    let scope = Scope::load(&state.db, &user).await?;
    let mut out = vec![];
    // shortcut: one full() query per incident (N+1), fine at 500 rows; batch it if the list grows.
    for i in list_rows(&state.db, &scope, &q, 500).await? {
        out.push(full(&state.db, &scope, i, false).await?);
    }
    Ok(Json(out))
}

/// The night, the open flag and the person's zones apply in SQL, so the cap
/// counts only rows they may see; the Rust filter is defence in depth.
async fn list_rows(db: &impl ConnectionTrait, scope: &Scope, q: &NightQuery, cap: i64) -> AppResult<Vec<Incident>> {
    let found: Vec<Incident> = rows(
        db,
        "SELECT to_jsonb(x) AS j FROM maint_incidents x WHERE ($1::date IS NULL OR x.duty_date = $1::date) AND (NOT $2 OR x.status <> 'Closed') \
         AND ($3::jsonb IS NULL OR x.area_id IN (SELECT jsonb_array_elements_text($3::jsonb)::uuid)) ORDER BY x.occurred_at DESC, x.id DESC LIMIT $4",
        vec![q.night.map(|n| n.to_string()).into(), q.open.into(), scope.sql(), cap.into()],
    )
    .await?;
    Ok(found.into_iter().filter(|i| scope.sees(i.area_id) && (!q.open || i.status != IncidentStatus::Closed)).collect())
}

async fn detail(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<IncidentFull>> {
    need_any(&user, READ)?;
    let scope = Scope::load(&state.db, &user).await?;
    let i = incident_for(&state.db, &scope, id, false).await?;
    Ok(Json(full(&state.db, &scope, i, true).await?))
}

/// SM-F07: records an incident against the duty night it happened in.
async fn create(State(state): State<AppState>, user: CurrentUser, Json(req): Json<NewIncident>) -> AppResult<Json<IncidentFull>> {
    need(&user, Permission::ManageIncidents)?;
    let scope = Scope::load(&state.db, &user).await?;
    let area = req.area_id.ok_or_else(|| AppError::bad("Pick where it happened."))?;
    scope.writable(area)?;
    let occurred = req.occurred_at.ok_or_else(|| AppError::bad("Record when it happened."))?;
    not_future(Some(occurred), "incident")?;
    let description = req.description.trim();
    if description.is_empty() {
        return Err(AppError::bad("Describe what happened."));
    }
    let priority = req.priority.ok_or_else(|| AppError::bad("Choose the priority."))?;
    if req.reporter_name.trim().is_empty() && req.reporter_worker_id.is_none() {
        return Err(AppError::bad("Record who reported it."));
    }
    for w in [req.reporter_worker_id, req.duty_officer_worker_id].into_iter().flatten() {
        if !exists(&state.db, "workers", w).await? {
            return Err(AppError::bad("Pick people from Personnel, or type the name."));
        }
    }
    let serial = req.form_serial.trim().to_uppercase();
    let local = occurred.with_timezone(&Local).naive_local();
    let night = duty_night(local);
    let txn = state.db.begin().await?;
    if !serial.is_empty() && super::count(&txn, "SELECT count(*) AS n FROM maint_incidents WHERE form_serial = $1", vec![serial.clone().into()]).await? > 0 {
        return Err(AppError::Conflict(format!("Incident form {serial} is already recorded.")));
    }
    let on_duty = roster(&txn, night).await?;
    let shifts: Vec<(NaiveTime, Option<NaiveTime>)> = on_duty.iter().filter_map(|s| parse_shift(&s.shift_time)).collect();
    let starts: Vec<NaiveTime> = shifts.iter().map(|(s, _)| *s).collect();
    // A shift with no morning end (such as a start-only "21:00") runs to the default end.
    let noon = NaiveTime::from_hms_opt(12, 0, 0).unwrap_or_default();
    let end = shifts.iter().map(|(_, e)| e.filter(|t| *t < noon).unwrap_or_else(morning_end)).max().unwrap_or_else(morning_end);
    let year = Local::now().year();
    let seq = next_seq(&txn, "maint_serials", &format!("INC-{year}")).await?;
    let reporter_name = match (req.reporter_name.trim(), req.reporter_worker_id) {
        ("", Some(w)) => on_duty.iter().find(|s| s.worker_id == Some(w)).map(|s| s.name.clone()).unwrap_or_default(),
        (n, _) => n.to_string(),
    };
    let i = Incident {
        id: Uuid::new_v4(),
        number: shared::maintenance::form_serial("INC", year, seq),
        occurred_at: occurred,
        area_id: area,
        location_detail: req.location_detail.trim().into(),
        category: req.category.trim().into(),
        description: description.into(),
        priority,
        reporter_name,
        reporter_worker_id: req.reporter_worker_id,
        form_serial: serial,
        duty_date: night,
        outside_duty_hours: !within_duty_hours(local, &starts, end),
        on_duty,
        duty_officer_worker_id: req.duty_officer_worker_id,
        duty_officer_name: req.duty_officer_name.trim().into(),
        dispatched_at: None,
        acknowledged_at: None,
        arrived_at: None,
        mitigated_at: None,
        closed_at: None,
        external_contact: String::new(),
        external_at: None,
        actions: String::new(),
        mitigation: String::new(),
        handover_notes: String::new(),
        status: IncidentStatus::Open,
        issue_id: None,
        created_by: Some(user.0.id),
        created_at: Utc::now(),
        version: 0,
    };
    insert(&txn, "maint_incidents", &i).await?;
    event(&txn, i.id, "recorded", json!({ "number": i.number, "duty_date": night, "outside_duty_hours": i.outside_duty_hours }), "", user.0.id).await?;
    let out = full(&txn, &scope, i, true).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[derive(Deserialize, Default)]
struct IncidentUpdate {
    version: i32,
    #[serde(default)]
    dispatched_at: Option<DateTime<Utc>>,
    #[serde(default)]
    acknowledged_at: Option<DateTime<Utc>>,
    #[serde(default)]
    arrived_at: Option<DateTime<Utc>>,
    #[serde(default)]
    mitigated_at: Option<DateTime<Utc>>,
    #[serde(default)]
    closed_at: Option<DateTime<Utc>>,
    #[serde(default)]
    external_contact: Option<String>,
    #[serde(default)]
    external_at: Option<DateTime<Utc>>,
    #[serde(default)]
    actions: Option<String>,
    #[serde(default)]
    mitigation: Option<String>,
    #[serde(default)]
    handover_notes: Option<String>,
    #[serde(default)]
    status: Option<IncidentStatus>,
    #[serde(default)]
    responders: Option<Vec<Uuid>>,
    #[serde(default)]
    duty_officer_worker_id: Option<Uuid>,
    #[serde(default)]
    duty_officer_name: Option<String>,
    /// Needed when a time already recorded is corrected.
    #[serde(default)]
    note: String,
}

/// Adds what happened next. Every change lands on the timeline; correcting a
/// time already recorded needs a note, and closed incidents don't change.
async fn update_incident(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<IncidentUpdate>) -> AppResult<Json<IncidentFull>> {
    need(&user, Permission::ManageIncidents)?;
    let scope = Scope::load(&state.db, &user).await?;
    for (t, what) in [(req.dispatched_at, "dispatch"), (req.acknowledged_at, "acknowledgment"), (req.arrived_at, "arrival"), (req.mitigated_at, "made-safe"), (req.closed_at, "closing"), (req.external_at, "external call")] {
        not_future(t, what)?;
    }
    if let Some(list) = &req.responders {
        for w in list {
            if !exists(&state.db, "workers", *w).await? {
                return Err(AppError::bad("Pick responders from Personnel."));
            }
        }
    }
    let txn = state.db.begin().await?;
    let mut i = incident_for(&txn, &scope, id, true).await?;
    if i.version != req.version {
        return Err(AppError::Conflict("This incident was changed by someone else. Reload it and try again.".into()));
    }
    if i.status == IncidentStatus::Closed {
        return Err(AppError::bad("This incident is closed. Record anything new as a new incident or on its concern."));
    }
    let before = serde_json::to_value(&i).map_err(super::internal)?;
    let mut corrected = false;
    macro_rules! time {
        ($f:ident) => {
            if let Some(t) = req.$f {
                corrected |= i.$f.is_some_and(|old| old != t);
                i.$f = Some(t);
            }
        };
    }
    time!(dispatched_at);
    time!(acknowledged_at);
    time!(arrived_at);
    time!(mitigated_at);
    time!(closed_at);
    time!(external_at);
    if corrected && req.note.trim().is_empty() {
        return Err(AppError::bad("Say why a recorded time is being corrected."));
    }
    for (field, value) in [(&mut i.external_contact, &req.external_contact), (&mut i.actions, &req.actions), (&mut i.mitigation, &req.mitigation), (&mut i.handover_notes, &req.handover_notes), (&mut i.duty_officer_name, &req.duty_officer_name)] {
        if let Some(v) = value {
            *field = v.trim().to_string();
        }
    }
    if let Some(w) = req.duty_officer_worker_id {
        if !exists(&txn, "workers", w).await? {
            return Err(AppError::bad("Pick the duty officer from Personnel."));
        }
        i.duty_officer_worker_id = Some(w);
    }
    if let Some(s) = req.status {
        i.status = s;
    }
    check_timeline(&i).map_err(AppError::bad)?;
    check_status(&i).map_err(AppError::bad)?;
    // What changed, field by field, for the timeline.
    let after = serde_json::to_value(&i).map_err(super::internal)?;
    let mut changes = serde_json::Map::new();
    if let (Some(b), Some(a)) = (before.as_object(), after.as_object()) {
        for (k, v) in a {
            if b.get(k) != Some(v) {
                changes.insert(k.clone(), json!({ "from": b.get(k), "to": v }));
            }
        }
    }
    if let Some(list) = &req.responders {
        txn.execute(st("DELETE FROM maint_incident_responders WHERE incident_id = $1", vec![i.id.into()])).await?;
        for w in list.iter().collect::<std::collections::HashSet<_>>() {
            txn.execute(st("INSERT INTO maint_incident_responders (incident_id, worker_id) VALUES ($1, $2)", vec![i.id.into(), (*w).into()])).await?;
        }
        changes.insert("responders".into(), json!(list));
    }
    if changes.is_empty() {
        return Err(AppError::bad("Nothing changed."));
    }
    let expect = i.version;
    i.version += 1;
    update(&txn, "maint_incidents", &i, Some(expect)).await?;
    event(&txn, i.id, if req.status.is_some_and(|s| s != IncidentStatus::Open) { "status" } else { "update" }, Value::Object(changes), &req.note, user.0.id).await?;
    let out = full(&txn, &scope, i, true).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct RepairConcern {
    #[serde(default)]
    title: String,
    #[serde(default)]
    description: String,
}

/// Opens a maintenance concern for the repair the incident needs (once). The
/// concern is visible to every maintenance reader, so it carries what needs
/// repairing, written for that purpose; the restricted incident narrative stays
/// on the incident (the concern only refers to its number).
async fn to_concern(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<RepairConcern>) -> AppResult<Json<IncidentFull>> {
    need(&user, Permission::ManageIncidents)?;
    need_any(&user, &[Permission::ManageIssues, Permission::EncodeInspections])?;
    let scope = Scope::load(&state.db, &user).await?;
    if req.title.trim().is_empty() || req.description.trim().is_empty() {
        return Err(AppError::bad("Describe the repair needed (title and what to fix). The incident details stay restricted."));
    }
    let txn = state.db.begin().await?;
    let mut i = incident_for(&txn, &scope, id, true).await?;
    if i.issue_id.is_some() {
        return Err(AppError::Conflict("This incident already has its concern.".into()));
    }
    let concern = NewConcern {
        area_id: Some(i.area_id),
        title: format!("{}: {}", i.number, req.title.trim()).chars().take(200).collect(),
        description: req.description.trim().into(),
        priority: Some(i.priority),
        location_detail: i.location_detail.clone(),
        reporter_name: format!("Incident {}", i.number),
        discovered_at: Some(i.occurred_at),
        ..Default::default()
    };
    let issue = create_concern(&txn, &scope, &concern, None, user.0.id).await?;
    txn.execute(st("UPDATE decision_alerts SET origin = 'Incident' WHERE id = $1", vec![issue.into()])).await?;
    i.issue_id = Some(issue);
    let expect = i.version;
    i.version += 1;
    update(&txn, "maint_incidents", &i, Some(expect)).await?;
    event(&txn, i.id, "concern", json!({ "issue_id": issue }), "", user.0.id).await?;
    let out = full(&txn, &scope, i, true).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

// ------------------------------------------------------------------ turnovers (SM-F12)

async fn list_turnovers(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Turnover>>> {
    need_any(&user, READ)?;
    let scope = Scope::load(&state.db, &user).await?;
    Ok(Json(rows(&state.db,
        "SELECT to_jsonb(x) AS j FROM maint_turnovers x WHERE ($1::jsonb IS NULL OR x.area_id IN (SELECT jsonb_array_elements_text($1::jsonb)::uuid)) \
         ORDER BY duty_date DESC, created_at DESC LIMIT 200", vec![scope.sql()]).await?))
}

#[derive(Deserialize)]
struct TurnoverArea { area_id: Option<Uuid> }

fn incoming_covers(user: &User, scope: &Scope, area: Option<Uuid>) -> bool {
    user.is_active && user.role.is_staff() && user.can(Permission::ManageIncidents) && user.can(Permission::AccessMaintenance)
        && match area {
            None => !user.role.zone_scoped(),
            Some(a) => !user.role.zone_scoped() || shared::access::works_in(user, a, |id| scope.parent(id)),
        }
}

async fn incoming_account(db: &impl ConnectionTrait, scope: &Scope, id: Uuid, area: Option<Uuid>) -> AppResult<User> {
    crate::entities::user::Entity::find_by_id(id).one(db).await?
        .and_then(crate::convert::user).filter(|u| incoming_covers(u, scope, area))
        .ok_or_else(|| AppError::bad("Choose an active incoming account that can manage incidents in this zone."))
}

/// A small operational picker, not the global directory. Only eligible
/// incoming accounts' ids and display names leave the server. The requester
/// is listed when eligible (an Office Admin may designate themselves, D-55);
/// the create form leaves them out itself.
async fn turnover_people(State(state): State<AppState>, user: CurrentUser, Query(q): Query<TurnoverArea>) -> AppResult<Json<Vec<TurnoverPerson>>> {
    need(&user, Permission::ManageIncidents)?;
    let scope = Scope::load(&state.db, &user).await?;
    match q.area_id {
        Some(a) => { scope.writable(a)?; }
        None if user.0.role.zone_scoped() => return Ok(Json(vec![])),
        None => {}
    }
    let people = crate::entities::user::Entity::find().all(&state.db).await?.into_iter()
        .filter_map(crate::convert::user)
        .filter(|u| incoming_covers(u, &scope, q.area_id))
        .map(|u| TurnoverPerson { id: u.id, name: u.name }).collect();
    Ok(Json(people))
}

#[derive(Deserialize)]
struct NewTurnover {
    duty_date: Option<NaiveDate>,
    #[serde(default)]
    area_id: Option<Uuid>,
    outgoing_name: String,
    #[serde(default)]
    outgoing_worker_id: Option<Uuid>,
    #[serde(default)]
    incoming_name: String,
    #[serde(default)]
    incoming_user_id: Option<Uuid>,
    #[serde(default)]
    incoming_worker_id: Option<Uuid>,
    #[serde(default)]
    unresolved: String,
    #[serde(default)]
    restricted_areas: String,
    #[serde(default)]
    pending_actions: String,
    #[serde(default)]
    responsible: String,
}

/// D-53 (C-26): the typed name is kept as written; the account's name fills it
/// only when none was typed.
fn incoming_name(typed: &str, account: Option<&User>) -> Result<String, &'static str> {
    match (typed.trim(), account) {
        ("", Some(u)) => Ok(u.name.clone()),
        ("", None) => Err("Name the incoming duty or choose its account."),
        (name, _) => Ok(name.into()),
    }
}

/// D-53: only the named account acknowledges, while it is still eligible, and
/// never the writer. A turnover with no account waits for the Office Admin.
fn may_acknowledge(t: &Turnover, me: &User, scope: &Scope) -> AppResult<()> {
    if t.acknowledged_at.is_some() {
        return Err(AppError::Conflict("This turnover is already acknowledged.".into()));
    }
    if t.created_by == Some(me.id) {
        return Err(AppError::forbidden("The incoming duty acknowledges the turnover, not the person who wrote it."));
    }
    match t.incoming_user_id {
        None => Err(AppError::forbidden("No incoming account is named yet. Ask the Office Admin to designate one.")),
        Some(n) if n != me.id => Err(AppError::forbidden("Only the named incoming account acknowledges this turnover.")),
        Some(_) if !incoming_covers(me, scope, t.area_id) => Err(AppError::forbidden("Your account can no longer acknowledge this turnover. Ask the Office Admin to designate another.")),
        Some(_) => Ok(()),
    }
}

/// D-55: the office designates while no account is named, or when the named
/// one (`named`, None when it no longer exists) can no longer acknowledge.
fn designation_open(t: &Turnover, named: Option<&User>, scope: &Scope) -> Result<(), &'static str> {
    if t.acknowledged_at.is_some() {
        return Err("This turnover is already acknowledged.");
    }
    if named.is_some_and(|u| incoming_covers(u, scope, t.area_id)) {
        return Err("The named incoming account can still acknowledge this turnover.");
    }
    Ok(())
}

/// The morning turnover lists the open incidents of its zone (all of them for
/// the whole estate), so nothing is lost between shifts.
async fn create_turnover(State(state): State<AppState>, user: CurrentUser, Json(req): Json<NewTurnover>) -> AppResult<Json<Turnover>> {
    need(&user, Permission::ManageIncidents)?;
    if req.outgoing_name.trim().is_empty() {
        return Err(AppError::bad("Name the outgoing duty."));
    }
    let scope = Scope::load(&state.db, &user).await?;
    match req.area_id {
        Some(a) => { scope.writable(a)?; }
        None if user.0.role.zone_scoped() => return Err(AppError::bad("Choose the turnover's zone.")),
        None => {}
    }
    let incoming = match req.incoming_user_id {
        Some(id) if id == user.0.id => return Err(AppError::bad("Choose a different incoming duty account.")),
        Some(id) => Some(incoming_account(&state.db, &scope, id, req.area_id).await?),
        None => None,
    };
    let incoming_name = incoming_name(&req.incoming_name, incoming.as_ref()).map_err(AppError::bad)?;
    for w in [req.outgoing_worker_id, req.incoming_worker_id].into_iter().flatten() {
        if !exists(&state.db, "workers", w).await? {
            return Err(AppError::bad("Pick people from Personnel, or type the name."));
        }
    }
    let included = req.area_id.map(|a| json!(scope.subtree(a)));
    let open: Vec<Incident> = rows(&state.db,
        "SELECT to_jsonb(x) AS j FROM maint_incidents x WHERE status <> 'Closed' \
         AND ($1::jsonb IS NULL OR area_id IN (SELECT jsonb_array_elements_text($1::jsonb)::uuid)) ORDER BY occurred_at", vec![included.into()]).await?;
    let t = Turnover {
        id: Uuid::new_v4(),
        area_id: req.area_id,
        duty_date: req.duty_date.unwrap_or_else(|| duty_night(Local::now().naive_local())),
        outgoing_name: req.outgoing_name.trim().into(),
        outgoing_worker_id: req.outgoing_worker_id,
        incoming_name,
        incoming_worker_id: req.incoming_worker_id,
        incoming_user_id: incoming.as_ref().map(|u| u.id),
        unresolved: req.unresolved.trim().into(),
        restricted_areas: req.restricted_areas.trim().into(),
        pending_actions: req.pending_actions.trim().into(),
        responsible: req.responsible.trim().into(),
        open_incidents: open.into_iter().map(|i| i.id).collect(),
        created_by: Some(user.0.id),
        created_at: Utc::now(),
        acknowledged_by: None,
        acknowledged_at: None,
        version: 0,
    };
    let txn = state.db.begin().await?;
    insert(&txn, "maint_turnovers", &t).await?;
    if let Some(u) = &incoming {
        crate::auth::audit(&txn, user.0.id, u.id, &format!("Named the incoming account for maintenance turnover {}", t.id)).await?;
    }
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(t))
}

/// The incoming duty acknowledges under their own account (not the writer's).
async fn acknowledge(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Turnover>> {
    need(&user, Permission::ManageIncidents)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let mut t: Turnover = row(&txn, "SELECT to_jsonb(x) AS j FROM maint_turnovers x WHERE id = $1 FOR UPDATE", vec![id.into()]).await?
        .filter(|t: &Turnover| t.area_id.map_or(!user.0.role.zone_scoped(), |a| scope.sees(a)))
        .ok_or_else(|| AppError::not_found("turnover"))?;
    may_acknowledge(&t, &user.0, &scope)?;
    let expect = t.version;
    t.acknowledged_by = Some(user.0.id);
    t.acknowledged_at = Some(Utc::now());
    t.version += 1;
    update(&txn, "maint_turnovers", &t, Some(expect)).await?;
    crate::auth::audit(&txn, user.0.id, user.0.id, &format!("Acknowledged maintenance turnover {id}")).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(t))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IncomingDecision {
    incoming_user_id: Uuid,
    reason: String,
}

/// Typed names are retained until the office identifies an actual account, or
/// a new one when the named account can no longer acknowledge (D-55). An
/// acknowledged turnover never changes, and each designation records a reason.
async fn designate_incoming(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<IncomingDecision>) -> AppResult<Json<Turnover>> {
    need(&user, Permission::ManageIncidents)?;
    if user.0.role != UserRole::OfficeAdmin {
        return Err(AppError::forbidden("The Office Admin designates the incoming account for legacy turnovers."));
    }
    if req.reason.trim().is_empty() || req.reason.chars().count() > 2000 { return Err(AppError::bad("Give the designation reason (up to 2,000 characters).")); }
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let mut t: Turnover = row(&txn, "SELECT to_jsonb(x) AS j FROM maint_turnovers x WHERE id = $1 FOR UPDATE", vec![id.into()]).await?.ok_or_else(|| AppError::not_found("turnover"))?;
    let named = match t.incoming_user_id {
        Some(n) => crate::entities::user::Entity::find_by_id(n).one(&txn).await?.and_then(crate::convert::user),
        None => None,
    };
    designation_open(&t, named.as_ref(), &scope).map_err(|m| AppError::Conflict(m.into()))?;
    if t.created_by == Some(req.incoming_user_id) { return Err(AppError::bad("The writer cannot be the incoming duty account.")); }
    let incoming = incoming_account(&txn, &scope, req.incoming_user_id, t.area_id).await?;
    let expect = t.version;
    let previous = t.incoming_user_id.replace(incoming.id);
    t.version += 1;
    // Keep the historical paper name; this is a designation, not a rewrite.
    update(&txn, "maint_turnovers", &t, Some(expect)).await?;
    let what = previous.map_or_else(|| "Designated incoming account".to_string(), |p| format!("Re-designated incoming account (was {p})"));
    crate::auth::audit(&txn, user.0.id, incoming.id, &format!("{what} for maintenance turnover {id}: {}", req.reason.trim())).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(t))
}

#[cfg(test)]
mod turnover_tests {
    use super::*;

    fn person(role: &str, zones: &[Uuid]) -> User {
        serde_json::from_value(json!({
            "id": Uuid::new_v4(), "name": "Ana Day", "role": role, "phone": "", "username": "", "assigned_area_ids": zones,
            "permissions": ["AccessMaintenance", "ManageIncidents"]
        }))
        .unwrap()
    }

    fn turnover(area: Option<Uuid>, writer: Uuid, incoming: Option<Uuid>) -> Turnover {
        serde_json::from_value(json!({
            "id": Uuid::new_v4(), "area_id": area, "duty_date": "2026-12-05", "outgoing_name": "Night duty", "incoming_name": "Day duty",
            "incoming_user_id": incoming, "created_by": writer, "created_at": Utc::now()
        }))
        .unwrap()
    }

    fn scope() -> Scope {
        Scope { areas: vec![], allowed: None }
    }

    #[test]
    fn a_typed_incoming_name_is_kept_as_written() {
        let ana = person("SiteMonitor", &[]);
        assert_eq!(incoming_name(" Day duty ", Some(&ana)).unwrap(), "Day duty", "never overwritten by the account's name");
        assert_eq!(incoming_name("", Some(&ana)).unwrap(), "Ana Day");
        assert_eq!(incoming_name("Day duty", None).unwrap(), "Day duty");
        assert!(incoming_name("  ", None).is_err());
    }

    #[test]
    fn only_the_named_eligible_account_acknowledges() {
        let zone = Uuid::new_v4();
        let (writer, ana, other) = (person("OfficeAdmin", &[]), person("SiteMonitor", &[zone]), person("SiteMonitor", &[zone]));
        let t = turnover(Some(zone), writer.id, Some(ana.id));
        assert!(may_acknowledge(&t, &ana, &scope()).is_ok());
        assert!(matches!(may_acknowledge(&t, &other, &scope()), Err(AppError::Forbidden(_))));
        assert!(matches!(may_acknowledge(&t, &writer, &scope()), Err(AppError::Forbidden(_))));
        assert!(matches!(may_acknowledge(&turnover(Some(zone), ana.id, Some(ana.id)), &ana, &scope()), Err(AppError::Forbidden(_))), "never the writer");
        assert!(matches!(may_acknowledge(&turnover(Some(zone), writer.id, None), &ana, &scope()), Err(AppError::Forbidden(_))), "a typed name waits for the office");
        assert!(may_acknowledge(&t, &User { assigned_area_ids: vec![], ..ana.clone() }, &scope()).is_err(), "moved out of the zone");
        assert!(may_acknowledge(&t, &User { permissions: vec![Permission::AccessMaintenance], ..ana.clone() }, &scope()).is_err(), "lost the incident grant");
        let done = Turnover { acknowledged_at: Some(Utc::now()), ..t };
        assert!(matches!(may_acknowledge(&done, &ana, &scope()), Err(AppError::Conflict(_))));
    }

    #[test]
    fn the_office_redesignates_only_when_the_named_account_cannot_act() {
        let zone = Uuid::new_v4();
        let (writer, ana) = (person("OfficeAdmin", &[]), person("SiteMonitor", &[zone]));
        assert!(designation_open(&turnover(Some(zone), writer.id, None), None, &scope()).is_ok(), "nobody named yet");
        let t = turnover(Some(zone), writer.id, Some(ana.id));
        assert!(designation_open(&t, Some(&ana), &scope()).is_err(), "the named account can still act");
        assert!(designation_open(&t, None, &scope()).is_ok(), "the account no longer exists");
        assert!(designation_open(&t, Some(&User { is_active: false, ..ana.clone() }), &scope()).is_ok(), "deactivated");
        assert!(designation_open(&t, Some(&User { assigned_area_ids: vec![], ..ana.clone() }), &scope()).is_ok(), "moved out of the zone");
        assert!(designation_open(&t, Some(&User { permissions: vec![Permission::AccessMaintenance], ..ana.clone() }), &scope()).is_ok(), "lost the incident grant");
        assert!(designation_open(&turnover(None, writer.id, Some(ana.id)), Some(&ana), &scope()).is_ok(), "a zone-limited account can't take a whole-estate turnover");
        let done = Turnover { acknowledged_at: Some(Utc::now()), ..t };
        assert!(designation_open(&done, None, &scope()).is_err(), "an acknowledged turnover never changes");
    }

    /// Newer incidents in other zones must not push a zone-limited reader's older ones out of the cap.
    #[tokio::test]
    async fn the_zone_night_and_open_filters_apply_before_the_cap() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let (mine, other) = (Uuid::new_v4(), Uuid::new_v4());
        let ins = |tag: &str, area: Uuid, status: &str, n: i32, age: i32| format!(
            "INSERT INTO maint_incidents (id, number, occurred_at, area_id, description, priority, reporter_name, duty_date, status) \
             SELECT gen_random_uuid(), '{tag}-{area}-' || g, now() - interval '{age} minutes' - g * interval '1 second', '{area}', 'Test', 'P3', 'T', date '2026-01-02', '{status}' \
             FROM generate_series(1, {n}) g"
        );
        txn.execute_unprepared(&ins("OTH", other, "Open", 520, 10)).await.unwrap();
        txn.execute_unprepared(&ins("MIN", mine, "Open", 3, 1000)).await.unwrap();
        txn.execute_unprepared(&ins("CLO", mine, "Closed", 2, 2000)).await.unwrap();
        let scope = Scope { areas: vec![], allowed: Some([mine].into()) };
        let q = |night: Option<NaiveDate>, open| NightQuery { night, open };
        let night = NaiveDate::from_ymd_opt(2026, 1, 2);
        let mine_only = |list: &[Incident]| list.iter().all(|i| i.area_id == mine);
        let all = list_rows(&txn, &scope, &q(None, false), 500).await.unwrap();
        assert_eq!((all.len(), mine_only(&all)), (5, true));
        assert_eq!(list_rows(&txn, &scope, &q(None, true), 500).await.unwrap().len(), 3, "open applies before the cap");
        assert_eq!(list_rows(&txn, &scope, &q(None, true), 2).await.unwrap().len(), 2);
        let on_night = list_rows(&txn, &scope, &q(night, true), 500).await.unwrap();
        assert_eq!((on_night.len(), mine_only(&on_night)), (3, true));
        txn.rollback().await.unwrap();
    }
}
