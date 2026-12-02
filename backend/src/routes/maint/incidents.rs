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
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::Deserialize;
use serde_json::{json, Value};
use shared::incidents::*;
use shared::maintenance::NewConcern;
use shared::Permission;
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
    let day = night.to_string();
    let Some(sched) = workforce::list_records(db, "duty_schedules").await?.into_iter().find(|s| text(&s["dateStr"]) == day) else {
        return Ok(vec![]);
    };
    let areas: HashMap<String, Value> = workforce::list_records(db, "duty_areas").await?.into_iter().map(|a| (text(&a["id"]), a)).collect();
    let workers: HashMap<String, (Uuid, String)> = workforce::people(db)
        .await?
        .iter()
        .map(workforce::worker_of)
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
    let all: Vec<Incident> = match q.night {
        Some(n) => rows(&state.db, "SELECT to_jsonb(x) AS j FROM maint_incidents x WHERE duty_date = $1::date ORDER BY occurred_at DESC", vec![n.to_string().into()]).await?,
        None => rows(&state.db, "SELECT to_jsonb(x) AS j FROM maint_incidents x ORDER BY occurred_at DESC LIMIT 500", vec![]).await?,
    };
    let mut out = vec![];
    for i in all.into_iter().filter(|i| scope.sees(i.area_id) && (!q.open || i.status != IncidentStatus::Closed)) {
        out.push(full(&state.db, &scope, i, false).await?);
    }
    Ok(Json(out))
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
    Ok(Json(rows(&state.db, "SELECT to_jsonb(x) AS j FROM maint_turnovers x ORDER BY duty_date DESC, created_at DESC LIMIT 200", vec![]).await?))
}

#[derive(Deserialize)]
struct NewTurnover {
    duty_date: Option<NaiveDate>,
    outgoing_name: String,
    #[serde(default)]
    outgoing_worker_id: Option<Uuid>,
    incoming_name: String,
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

/// The morning turnover lists every incident still open, so nothing is lost
/// between shifts.
async fn create_turnover(State(state): State<AppState>, user: CurrentUser, Json(req): Json<NewTurnover>) -> AppResult<Json<Turnover>> {
    need(&user, Permission::ManageIncidents)?;
    if req.outgoing_name.trim().is_empty() || req.incoming_name.trim().is_empty() {
        return Err(AppError::bad("Name the outgoing and the incoming duty."));
    }
    for w in [req.outgoing_worker_id, req.incoming_worker_id].into_iter().flatten() {
        if !exists(&state.db, "workers", w).await? {
            return Err(AppError::bad("Pick people from Personnel, or type the name."));
        }
    }
    // Every open incident, whoever writes it: the night duty covers the whole
    // estate. The list holds ids only; reading an incident still checks zones.
    let open: Vec<Incident> = rows(&state.db, "SELECT to_jsonb(x) AS j FROM maint_incidents x WHERE status <> 'Closed' ORDER BY occurred_at", vec![]).await?;
    let t = Turnover {
        id: Uuid::new_v4(),
        duty_date: req.duty_date.unwrap_or_else(|| duty_night(Local::now().naive_local())),
        outgoing_name: req.outgoing_name.trim().into(),
        outgoing_worker_id: req.outgoing_worker_id,
        incoming_name: req.incoming_name.trim().into(),
        incoming_worker_id: req.incoming_worker_id,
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
    insert(&state.db, "maint_turnovers", &t).await?;
    notify(&state).await;
    Ok(Json(t))
}

/// The incoming duty acknowledges under their own account (not the writer's).
async fn acknowledge(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Turnover>> {
    need(&user, Permission::ManageIncidents)?;
    let txn = state.db.begin().await?;
    let mut t: Turnover = row(&txn, "SELECT to_jsonb(x) AS j FROM maint_turnovers x WHERE id = $1 FOR UPDATE", vec![id.into()]).await?.ok_or_else(|| AppError::not_found("turnover"))?;
    if t.acknowledged_at.is_some() {
        return Err(AppError::Conflict("This turnover is already acknowledged.".into()));
    }
    if t.created_by == Some(user.0.id) {
        return Err(AppError::forbidden("The incoming duty acknowledges the turnover, not the person who wrote it."));
    }
    let expect = t.version;
    t.acknowledged_by = Some(user.0.id);
    t.acknowledged_at = Some(Utc::now());
    t.version += 1;
    update(&txn, "maint_turnovers", &t, Some(expect)).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(t))
}
