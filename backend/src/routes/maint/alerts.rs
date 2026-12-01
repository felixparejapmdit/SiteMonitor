//! Phase 6: maintenance alerts, the live dashboard and frozen report snapshots.
//!
//! A sweep (every 5 minutes from the existing scheduler tick, or on demand)
//! finds what needs attention, keeps one alert per rule/record/window, raises
//! the escalation level from the alert's original age (never reset), and
//! resolves alerts whose condition has cleared. Snoozing needs a reason and
//! an expiry. Snapshots freeze the counts at 06:00 and 18:00, weekly and
//! monthly; the existing 00:00/07:00/07:30/17:00 jobs are untouched.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, Utc, Weekday};
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::Deserialize;
use serde_json::{json, Value};
use shared::incidents::duty_night;
use shared::maint_alerts::*;
use shared::maintenance::Priority;
use shared::Permission;
use uuid::Uuid;

use super::foundation::READERS;
use super::{internal, need_any, notify, row, rows, st, today, update, Scope};
use crate::error::{AppError, AppResult};
use crate::services::{all_areas, load_settings};
use crate::state::{AppState, CurrentUser};

const INCIDENT_READERS: &[Permission] = &[Permission::ViewIncidents, Permission::ManageIncidents];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/maintenance/dashboard", get(dashboard))
        .route("/maintenance/alerts", get(list))
        .route("/maintenance/alerts/sweep", post(sweep_now))
        .route("/maintenance/alerts/{id}/ack", post(ack))
        .route("/maintenance/alerts/{id}/snooze", post(snooze))
        .route("/maintenance/snapshots", get(list_snapshots).post(take_now))
        .route("/maintenance/snapshots/{id}", get(snapshot))
}

struct Found {
    rule: AlertRule,
    record_id: Uuid,
    window: String,
    priority: Priority,
    title: String,
    body: String,
    area_id: Option<Uuid>,
    link: &'static str,
    since: DateTime<Utc>,
}

fn prio(s: &str) -> Priority {
    Priority::ALL.into_iter().find(|p| p.as_str() == s).unwrap_or(Priority::P3)
}

async fn q(db: &impl ConnectionTrait, sql: &str, v: Vec<sea_orm::Value>) -> AppResult<Vec<Value>> {
    Ok(db.query_all(st(sql, v)).await?.into_iter().filter_map(|r| r.try_get::<Value>("", "j").ok()).collect())
}

fn uuid(v: &Value) -> Option<Uuid> {
    v.as_str().and_then(|s| Uuid::parse_str(s).ok())
}

fn ts(v: &Value) -> Option<DateTime<Utc>> {
    serde_json::from_value(v.clone()).ok()
}

/// Everything that needs attention right now, by rule.
async fn detect(db: &impl ConnectionTrait) -> AppResult<Vec<Found>> {
    let now = Utc::now();
    let day = today().to_string();
    let mut out = vec![];
    for r in q(db, "SELECT jsonb_build_object('id', id, 'area', area_id, 'due', due_on, 'status', status) AS j FROM maint_occurrences WHERE due_on < $1::date AND status IN ('Scheduled', 'Issued', 'Missing')", vec![day.clone().into()]).await? {
        let Some(id) = uuid(&r["id"]) else { continue };
        out.push(Found { rule: AlertRule::MissedInspection, record_id: id, window: String::new(), priority: Priority::P3, title: format!("Inspection due {} not done ({})", r["due"].as_str().unwrap_or(""), r["status"].as_str().unwrap_or("")), body: String::new(), area_id: uuid(&r["area"]), link: "/maintenance/forms", since: now });
    }
    let concerns = q(
        db,
        "SELECT jsonb_build_object('id', d.issue_id, 'p', d.priority, 'status', d.status, 'target', d.target_date, 'at', d.encoded_at, 'title', a.title, 'area', a.area_id) AS j \
         FROM maint_concern_details d JOIN decision_alerts a ON a.id = d.issue_id WHERE d.status NOT IN ('Closed', 'Cancelled')",
        vec![],
    )
    .await?;
    for c in concerns {
        let Some(id) = uuid(&c["id"]) else { continue };
        let p = prio(c["p"].as_str().unwrap_or(""));
        let title = c["title"].as_str().unwrap_or("").to_string();
        if c["status"] == "Open" {
            out.push(Found { rule: AlertRule::UnacknowledgedConcern, record_id: id, window: String::new(), priority: p, title: format!("Not yet triaged: {title}"), body: String::new(), area_id: uuid(&c["area"]), link: "/maintenance/concerns", since: ts(&c["at"]).unwrap_or(now) });
        }
        if let Some(t) = c["target"].as_str().and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()).filter(|t| *t < today()) {
            out.push(Found { rule: AlertRule::OverdueConcern, record_id: id, window: t.to_string(), priority: p, title: format!("Past its target date {t}: {title}"), body: String::new(), area_id: uuid(&c["area"]), link: "/maintenance/concerns", since: now });
        }
    }
    let work = q(
        db,
        "SELECT jsonb_build_object('id', w.id, 'p', w.priority, 'status', w.status, 'title', w.title, 'area', w.area_id, 'done', w.completed_at, \
         'last', (SELECT max(at) FROM maint_work_events e WHERE e.work_order_id = w.id)) AS j FROM maint_work_orders w WHERE w.status NOT IN ('Closed', 'Cancelled')",
        vec![],
    )
    .await?;
    for w in work {
        let Some(id) = uuid(&w["id"]) else { continue };
        let title = w["title"].as_str().unwrap_or("").to_string();
        if w["status"] == "AwaitingVerification" {
            if let Some(done) = ts(&w["done"]).filter(|d| *d < now - Duration::days(2)) {
                out.push(Found { rule: AlertRule::UnverifiedWork, record_id: id, window: done.date_naive().to_string(), priority: Priority::P3, title: format!("Waiting for verification: {title}"), body: String::new(), area_id: uuid(&w["area"]), link: "/maintenance/work-orders", since: done });
            }
        } else if let Some(last) = ts(&w["last"]).filter(|l| *l < now - Duration::days(7)) {
            out.push(Found { rule: AlertRule::StaleWork, record_id: id, window: last.date_naive().to_string(), priority: prio(w["p"].as_str().unwrap_or("")), title: format!("No progress for a week: {title}"), body: String::new(), area_id: uuid(&w["area"]), link: "/maintenance/work-orders", since: last });
        }
    }
    let horizon = (today() + Duration::days(30)).to_string();
    for a in q(
        db,
        "SELECT jsonb_build_object('id', p.asset_id, 'name', x.name, 'area', x.current_area_id, 'svc', p.next_service_due, 'cert', p.certificate_expiry) AS j \
         FROM maint_asset_profiles p JOIN assets x ON x.id = p.asset_id WHERE NOT x.is_retired AND (p.next_service_due <= $1::date OR p.certificate_expiry <= $1::date)",
        vec![horizon.into()],
    )
    .await?
    {
        let Some(id) = uuid(&a["id"]) else { continue };
        let name = a["name"].as_str().unwrap_or("").to_string();
        if let Some(d) = a["svc"].as_str().and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()).filter(|d| *d <= today() + Duration::days(7)) {
            out.push(Found { rule: AlertRule::ServiceDue, record_id: id, window: d.to_string(), priority: if d < today() { Priority::P2 } else { Priority::P3 }, title: format!("Service due {d}: {name}"), body: String::new(), area_id: uuid(&a["area"]), link: "/maintenance/equipment-care", since: now });
        }
        if let Some(d) = a["cert"].as_str().and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()) {
            out.push(Found { rule: AlertRule::CertificateDue, record_id: id, window: d.to_string(), priority: Priority::P2, title: format!("Certificate expires {d}: {name}"), body: String::new(), area_id: uuid(&a["area"]), link: "/maintenance/equipment-care", since: now });
        }
    }
    for r in q(
        db,
        "SELECT jsonb_build_object('id', r.id, 'name', x.name, 'area', x.current_area_id, 'at', r.taken_at, 'params', r.out_of_limit) AS j FROM maint_readings r JOIN assets x ON x.id = r.asset_id \
         WHERE jsonb_array_length(r.out_of_limit) > 0 AND r.taken_at > now() - interval '7 days' AND NOT EXISTS (SELECT 1 FROM maint_readings t WHERE t.retest_of = r.id)",
        vec![],
    )
    .await?
    {
        let Some(id) = uuid(&r["id"]) else { continue };
        let params: Vec<String> = serde_json::from_value(r["params"].clone()).unwrap_or_default();
        out.push(Found { rule: AlertRule::OutOfLimitReading, record_id: id, window: String::new(), priority: Priority::P2, title: format!("{} outside limits ({}), no retest", r["name"].as_str().unwrap_or(""), params.join(", ")), body: String::new(), area_id: uuid(&r["area"]), link: "/maintenance/equipment-care", since: ts(&r["at"]).unwrap_or(now) });
    }
    db.execute(st("UPDATE maint_pm_occurrences SET status = 'Missed' WHERE status = 'Due' AND window_end < $1::date", vec![day.into()])).await?;
    for o in q(
        db,
        "SELECT jsonb_build_object('id', o.id, 'title', p.title, 'area', p.area_id, 'due', o.due_on) AS j FROM maint_pm_occurrences o JOIN maint_pm_plans p ON p.id = o.plan_id \
         WHERE o.status = 'Missed' AND o.due_on > now() - interval '60 days'",
        vec![],
    )
    .await?
    {
        let Some(id) = uuid(&o["id"]) else { continue };
        out.push(Found { rule: AlertRule::MissedPreventive, record_id: id, window: String::new(), priority: Priority::P3, title: format!("Missed preventive task due {}: {}", o["due"].as_str().unwrap_or(""), o["title"].as_str().unwrap_or("")), body: String::new(), area_id: uuid(&o["area"]), link: "/maintenance/equipment-care", since: now });
    }
    for i in q(db, "SELECT jsonb_build_object('id', id, 'p', priority, 'num', number, 'area', area_id, 'at', occurred_at) AS j FROM maint_incidents WHERE status <> 'Closed' AND occurred_at < now() - interval '12 hours'", vec![]).await? {
        let Some(id) = uuid(&i["id"]) else { continue };
        out.push(Found { rule: AlertRule::OpenIncident, record_id: id, window: String::new(), priority: prio(i["p"].as_str().unwrap_or("")), title: format!("Incident {} still open", i["num"].as_str().unwrap_or("")), body: String::new(), area_id: uuid(&i["area"]), link: "/maintenance/emergency", since: ts(&i["at"]).unwrap_or(now) });
    }
    // Tonight's posts with fewer people than the duty area needs.
    let night = duty_night(Local::now().naive_local());
    // Personnel records are encrypted at rest: read them through the workforce service.
    let night_key = night.to_string();
    let schedule = crate::services::workforce::list_records(db, "duty_schedules").await?.into_iter().find(|s| s["dateStr"].as_str() == Some(night_key.as_str()));
    let mut filled: HashMap<String, i64> = HashMap::new();
    for a in schedule.as_ref().and_then(|s| s["assignments"].as_array()).cloned().unwrap_or_default() {
        *filled.entry(a["areaId"].as_str().unwrap_or("").to_string()).or_default() += 1;
    }
    for area in crate::services::workforce::list_records(db, "duty_areas").await? {
        let id = area["id"].as_str().unwrap_or("").to_string();
        let needed = area["workersNeeded"].as_i64().unwrap_or(1);
        let have = filled.get(&id).copied().unwrap_or(0);
        if have < needed {
            out.push(Found { rule: AlertRule::VacantDuty, record_id: Uuid::nil(), window: format!("{night}:{id}"), priority: Priority::P2, title: format!("{} has {have} of {needed} on duty tonight ({night})", area["name"].as_str().unwrap_or("A duty post")), body: String::new(), area_id: None, link: "/operations", since: now });
        }
    }
    Ok(out)
}

/// Runs the rules, stores new alerts once, resolves cleared ones and raises
/// escalation levels. Called by the scheduler and by "check now".
pub async fn sweep(state: &AppState) -> AppResult<String> {
    let targets = load_settings(&state.db).await?.maint_alert_targets;
    let now = Utc::now();
    let txn = state.db.begin().await?;
    let found = detect(&txn).await?;
    let mut keys = vec![];
    let mut fresh = 0u64;
    for f in &found {
        let key = format!("{:?}:{}:{}", f.rule, f.record_id, f.window);
        keys.push(key.clone());
        let a = MaintAlert {
            id: Uuid::new_v4(),
            rule: f.rule,
            record_id: f.record_id,
            dedupe_key: key,
            priority: f.priority,
            title: f.title.clone(),
            body: f.body.clone(),
            area_id: f.area_id,
            link: f.link.into(),
            first_seen_at: f.since.min(now),
            last_seen_at: now,
            escalation_level: 0,
            escalated_at: None,
            acknowledged_by: None,
            acknowledged_at: None,
            snoozed_until: None,
            snooze_reason: String::new(),
            resolved_at: None,
            version: 0,
        };
        let j = serde_json::to_value(&a).map_err(internal)?;
        let r = txn
            .query_one(st(
                "INSERT INTO maint_alerts SELECT * FROM jsonb_populate_record(NULL::maint_alerts, $1) \
                 ON CONFLICT (dedupe_key) DO UPDATE SET last_seen_at = excluded.last_seen_at, title = excluded.title, priority = excluded.priority, resolved_at = NULL \
                 RETURNING (xmax = 0) AS inserted",
                vec![j.into()],
            ))
            .await?;
        if r.and_then(|r| r.try_get::<bool>("", "inserted").ok()).unwrap_or(false) {
            fresh += 1;
        }
    }
    let resolved = txn
        .execute(st(
            "UPDATE maint_alerts SET resolved_at = now(), version = version + 1 WHERE resolved_at IS NULL AND dedupe_key NOT IN (SELECT jsonb_array_elements_text($1))",
            vec![json!(keys).into()],
        ))
        .await?
        .rows_affected();
    let mut escalated = 0u64;
    let live: Vec<MaintAlert> = rows(&txn, "SELECT to_jsonb(x) AS j FROM maint_alerts x WHERE resolved_at IS NULL AND acknowledged_at IS NULL", vec![]).await?;
    for mut a in live.into_iter().filter(|a| a.is_live(now)) {
        let level = escalation_level(a.first_seen_at, now, targets.ack_within(a.priority));
        if level > a.escalation_level {
            a.escalation_level = level;
            a.escalated_at = Some(now);
            a.version += 1;
            update(&txn, "maint_alerts", &a, None).await?;
            escalated += 1;
        }
    }
    txn.commit().await?;
    if fresh + resolved + escalated > 0 {
        notify(state).await;
    }
    Ok(format!("{} conditions; {fresh} new alerts, {resolved} resolved, {escalated} escalated.", found.len()))
}

/// Who may see an alert: incident alerts only for the incident permissions.
fn visible(user: &CurrentUser, scope: &Scope, a: &MaintAlert) -> bool {
    let perm_ok = if a.rule == AlertRule::OpenIncident { INCIDENT_READERS.iter().any(|p| user.0.can(*p)) } else { true };
    perm_ok && a.area_id.is_none_or(|area| scope.sees(area))
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    all: bool,
}

async fn list(State(state): State<AppState>, user: CurrentUser, Query(lq): Query<ListQuery>) -> AppResult<Json<Vec<MaintAlert>>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let sql = if lq.all { "SELECT to_jsonb(x) AS j FROM maint_alerts x ORDER BY last_seen_at DESC LIMIT 500" } else { "SELECT to_jsonb(x) AS j FROM maint_alerts x WHERE resolved_at IS NULL" };
    let mut out: Vec<MaintAlert> = rows::<MaintAlert>(&state.db, sql, vec![]).await?.into_iter().filter(|a| visible(&user, &scope, a)).collect();
    if !lq.all {
        out.sort_by(|a, b| (a.priority, std::cmp::Reverse(a.escalation_level), a.first_seen_at).cmp(&(b.priority, std::cmp::Reverse(b.escalation_level), b.first_seen_at)));
    }
    Ok(Json(out))
}

async fn sweep_now(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    need_any(&user, READERS)?;
    Ok(Json(json!({ "summary": sweep(&state).await? })))
}

async fn alert_for(db: &impl ConnectionTrait, user: &CurrentUser, scope: &Scope, id: Uuid) -> AppResult<MaintAlert> {
    row::<MaintAlert>(db, "SELECT to_jsonb(x) AS j FROM maint_alerts x WHERE id = $1 FOR UPDATE", vec![id.into()])
        .await?
        .filter(|a| visible(user, scope, a))
        .ok_or_else(|| AppError::not_found("alert"))
}

/// Acknowledging stops further escalation; it doesn't resolve the alert.
async fn ack(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<MaintAlert>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let mut a = alert_for(&txn, &user, &scope, id).await?;
    if a.acknowledged_at.is_some() {
        return Err(AppError::Conflict("Already acknowledged.".into()));
    }
    a.acknowledged_by = Some(user.0.id);
    a.acknowledged_at = Some(Utc::now());
    a.version += 1;
    update(&txn, "maint_alerts", &a, None).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(a))
}

#[derive(Deserialize)]
struct SnoozeRequest {
    until: DateTime<Utc>,
    reason: String,
}

async fn snooze(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<SnoozeRequest>) -> AppResult<Json<MaintAlert>> {
    need_any(&user, READERS)?;
    if req.reason.trim().is_empty() {
        return Err(AppError::bad("Say why the alert can wait."));
    }
    let now = Utc::now();
    if req.until <= now || req.until > now + Duration::days(7) {
        return Err(AppError::bad("Snooze for up to seven days."));
    }
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let mut a = alert_for(&txn, &user, &scope, id).await?;
    if a.priority == Priority::P1 {
        return Err(AppError::bad("P1 alerts can't be snoozed; acknowledge them instead."));
    }
    a.snoozed_until = Some(req.until);
    a.snooze_reason = req.reason.trim().into();
    a.version += 1;
    update(&txn, "maint_alerts", &a, None).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(a))
}

// ------------------------------------------------------------------ dashboard and snapshots

fn day_of(v: &Value) -> Option<NaiveDate> {
    v.as_str().and_then(|s| NaiveDate::parse_from_str(&s[..s.len().min(10)], "%Y-%m-%d").ok())
}

/// The counts, limited to what the scope can see; "in period" counts start at `from`.
pub(crate) async fn stats(db: &impl ConnectionTrait, scope: &Scope, from: NaiveDate) -> AppResult<MaintStats> {
    let day = today();
    let sees = |v: &Value| uuid(v).is_none_or(|a| scope.sees(a));
    let local_day = |v: &Value| ts(v).map(|t| t.with_timezone(&Local).date_naive());
    let mut s = MaintStats::default();
    for c in q(db, "SELECT jsonb_build_object('p', d.priority, 'status', d.status, 'target', d.target_date, 'closed', d.closed_at, 'area', a.area_id) AS j FROM maint_concern_details d JOIN decision_alerts a ON a.id = d.issue_id", vec![]).await? {
        if !sees(&c["area"]) {
            continue;
        }
        let active = !matches!(c["status"].as_str(), Some("Closed" | "Cancelled"));
        if active {
            let i = Priority::ALL.iter().position(|p| Some(p.as_str()) == c["p"].as_str()).unwrap_or(2);
            s.concerns_open[i] += 1;
            if day_of(&c["target"]).is_some_and(|t| t < day) {
                s.concerns_overdue += 1;
            }
        } else if local_day(&c["closed"]).is_some_and(|d| d >= from) {
            s.concerns_closed_in_period += 1;
        }
    }
    for w in q(db, "SELECT jsonb_build_object('status', status, 'closed', closed_at, 'area', area_id) AS j FROM maint_work_orders", vec![]).await? {
        if !sees(&w["area"]) {
            continue;
        }
        match w["status"].as_str() {
            Some("Closed") => s.work_closed_in_period += local_day(&w["closed"]).is_some_and(|d| d >= from) as i64,
            Some("Cancelled") => {}
            Some("AwaitingVerification") => {
                s.work_open += 1;
                s.work_awaiting_verification += 1;
            }
            _ => s.work_open += 1,
        }
    }
    for o in q(db, "SELECT jsonb_build_object('status', status, 'due', due_on, 'area', area_id) AS j FROM maint_occurrences WHERE due_on BETWEEN $1::date AND $2::date", vec![from.to_string().into(), day.to_string().into()]).await? {
        if !sees(&o["area"]) {
            continue;
        }
        s.inspections_due += 1;
        match o["status"].as_str() {
            Some("Encoded") => s.inspections_encoded += 1,
            Some("Scheduled" | "Issued" | "Missing") if day_of(&o["due"]).is_some_and(|d| d < day) => s.inspections_missed += 1,
            _ => {}
        }
    }
    for o in q(db, "SELECT jsonb_build_object('status', o.status, 'due', o.due_on, 'done', o.done_at, 'area', p.area_id) AS j FROM maint_pm_occurrences o JOIN maint_pm_plans p ON p.id = o.plan_id", vec![]).await? {
        if !sees(&o["area"]) {
            continue;
        }
        match o["status"].as_str() {
            Some("Due") if day_of(&o["due"]).is_some_and(|d| d <= day) => s.pm_due += 1,
            Some("Missed") if day_of(&o["due"]).is_some_and(|d| d >= from - Duration::days(60)) => s.pm_missed += 1,
            Some("Done") if local_day(&o["done"]).is_some_and(|d| d >= from) => s.pm_done_in_period += 1,
            _ => {}
        }
    }
    for i in q(db, "SELECT jsonb_build_object('status', status, 'night', duty_date, 'area', area_id) AS j FROM maint_incidents", vec![]).await? {
        if !sees(&i["area"]) {
            continue;
        }
        s.incidents_open += (i["status"] != "Closed") as i64;
        s.incidents_in_period += day_of(&i["night"]).is_some_and(|d| d >= from - Duration::days(1)) as i64;
    }
    for r in q(db, "SELECT jsonb_build_object('at', r.taken_at, 'area', x.current_area_id) AS j FROM maint_readings r JOIN assets x ON x.id = r.asset_id WHERE jsonb_array_length(r.out_of_limit) > 0", vec![]).await? {
        if sees(&r["area"]) && local_day(&r["at"]).is_some_and(|d| d >= from) {
            s.readings_out_of_limit_in_period += 1;
        }
    }
    for a in q(db, "SELECT jsonb_build_object('area', x.current_area_id) AS j FROM maint_asset_profiles p JOIN assets x ON x.id = p.asset_id WHERE p.out_of_service", vec![]).await? {
        s.equipment_out_of_service += sees(&a["area"]) as i64;
    }
    let now = Utc::now();
    for a in rows::<MaintAlert>(db, "SELECT to_jsonb(x) AS j FROM maint_alerts x WHERE resolved_at IS NULL", vec![]).await? {
        if a.is_live(now) && a.area_id.is_none_or(|x| scope.sees(x)) {
            s.alerts_live += 1;
            s.alerts_escalated += (a.escalation_level > 0 && a.acknowledged_at.is_none()) as i64;
        }
    }
    Ok(s)
}

async fn dashboard(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<MaintStats>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    Ok(Json(stats(&state.db, &scope, today()).await?))
}

/// Freezes the estate-wide counts for a period, once (the scheduler and the
/// office's "take now" share the same unique period key).
pub async fn take_snapshot(state: &AppState, kind: SnapshotKind, by: Option<Uuid>) -> AppResult<ReportSnapshot> {
    let scope = Scope { areas: all_areas(&state.db).await?, allowed: None };
    let day = today();
    let key = kind.period_key(day);
    if let Some(existing) = row::<ReportSnapshot>(&state.db, "SELECT to_jsonb(x) AS j FROM maint_report_snapshots x WHERE kind = $1 AND period_key = $2", vec![format!("{kind:?}").into(), key.clone().into()]).await? {
        return Ok(existing);
    }
    let start = kind.period_start(day);
    let snap = ReportSnapshot { id: Uuid::new_v4(), kind, period_key: key, period_start: start, taken_at: Utc::now(), stats: stats(&state.db, &scope, start).await?, taken_by: by };
    let j = serde_json::to_value(&snap).map_err(internal)?;
    state
        .db
        .execute(st("INSERT INTO maint_report_snapshots SELECT * FROM jsonb_populate_record(NULL::maint_report_snapshots, $1) ON CONFLICT (kind, period_key) DO NOTHING", vec![j.into()]))
        .await?;
    notify(state).await;
    Ok(snap)
}

/// The scheduler's snapshot times: 06:00 (plus the week on Mondays and the
/// month on the 1st) and 18:00.
pub async fn scheduled_snapshots(state: &AppState, hm: &str) {
    let d = Local::now().date_naive();
    let kinds: Vec<SnapshotKind> = match hm {
        "06:00" => {
            let mut k = vec![SnapshotKind::Morning];
            if d.weekday() == Weekday::Mon {
                k.push(SnapshotKind::Weekly);
            }
            if d.day() == 1 {
                k.push(SnapshotKind::Monthly);
            }
            k
        }
        "18:00" => vec![SnapshotKind::Evening],
        _ => vec![],
    };
    for k in kinds {
        match take_snapshot(state, k, None).await {
            Ok(s) => tracing::info!(kind = ?s.kind, period = %s.period_key, "maintenance snapshot saved"),
            Err(e) => tracing::warn!(error = %e, "maintenance snapshot failed"),
        }
    }
}

/// Snapshots are estate-wide, so zone-limited monitors don't read them.
fn office_only(user: &CurrentUser) -> AppResult<()> {
    need_any(user, READERS)?;
    if user.0.role == shared::UserRole::SiteMonitor {
        return Err(AppError::forbidden("Estate-wide reports are for the office."));
    }
    Ok(())
}

async fn list_snapshots(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<ReportSnapshot>>> {
    office_only(&user)?;
    Ok(Json(rows(&state.db, "SELECT to_jsonb(x) AS j FROM maint_report_snapshots x ORDER BY taken_at DESC LIMIT 200", vec![]).await?))
}

async fn snapshot(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<ReportSnapshot>> {
    office_only(&user)?;
    row(&state.db, "SELECT to_jsonb(x) AS j FROM maint_report_snapshots x WHERE id = $1", vec![id.into()]).await?.map(Json).ok_or_else(|| AppError::not_found("snapshot"))
}

#[derive(Deserialize)]
struct TakeRequest {
    kind: SnapshotKind,
}

async fn take_now(State(state): State<AppState>, user: CurrentUser, Json(req): Json<TakeRequest>) -> AppResult<Json<ReportSnapshot>> {
    office_only(&user)?;
    Ok(Json(take_snapshot(&state, req.kind, Some(user.0.id)).await?))
}
