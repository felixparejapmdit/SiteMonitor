//! Phase 6: maintenance alerts, the live dashboard and frozen report snapshots.
//!
//! A sweep (every 5 minutes from the existing scheduler tick, or on demand)
//! finds what needs attention, keeps one alert per rule/record/window, raises
//! the escalation level from the alert's original age (never reset), and
//! resolves alerts whose condition has cleared. Snoozing needs a reason and an
//! expiry; a P1 can't be snoozed. Snapshots are taken at 06:00 (the night),
//! 18:00 (the day), Monday 07:00 (the prior week) and the 1st at 08:00 (the
//! prior month), late if the server was down; taking one again makes a new
//! revision with its reason. The existing 00:00/07:00/07:30/17:00 jobs and the
//! Construction reports are untouched.

use std::collections::{HashMap, HashSet};

use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Duration, Local, NaiveDate, NaiveTime, TimeZone, Utc};
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::Deserialize;
use serde_json::{json, Value};
use shared::incidents::duty_night;
use shared::maint_alerts::*;
use shared::maintenance::Priority;
use shared::{Permission, UserRole};
use uuid::Uuid;

use super::foundation::READERS;
use super::{count, internal, need, need_any, notify, row, rows, st, today, update, Scope};
use crate::error::{AppError, AppResult};
use crate::services::{all_areas, load_settings};
use crate::state::{AppState, CurrentUser};

const INCIDENT_READERS: &[Permission] = &[Permission::ViewIncidents, Permission::ManageIncidents];

fn sees_incidents(user: &CurrentUser) -> bool {
    INCIDENT_READERS.iter().any(|p| user.0.can(*p))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/maintenance/dashboard", get(dashboard))
        .route("/maintenance/zones", get(zone_board))
        .route("/maintenance/alerts", get(list))
        .route("/maintenance/alerts/critical", get(critical))
        .route("/maintenance/alerts/sweep", post(sweep_now))
        .route("/maintenance/alerts/{id}/ack", post(ack))
        .route("/maintenance/alerts/{id}/snooze", post(snooze))
        .route("/maintenance/snapshots", get(list_snapshots).post(take_now))
        .route("/maintenance/snapshots/{id}", get(snapshot))
        .route("/maintenance/snapshots/{id}/approve", post(approve))
        .route("/maintenance/snapshots/{id}/csv", get(csv))
}

struct Found {
    rule: AlertRule,
    record_id: Uuid,
    window: String,
    priority: Priority,
    title: String,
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

fn day_of(v: &Value) -> Option<NaiveDate> {
    v.as_str().and_then(|s| NaiveDate::parse_from_str(&s[..s.len().min(10)], "%Y-%m-%d").ok())
}

/// Local midnight at the start of a day, in UTC.
pub(crate) fn local_start(d: NaiveDate) -> DateTime<Utc> {
    Local.from_local_datetime(&d.and_time(NaiveTime::MIN)).earliest().map(|t| t.with_timezone(&Utc)).unwrap_or_else(|| d.and_time(NaiveTime::MIN).and_utc())
}

/// Everything that needs attention right now, by rule.
async fn detect(db: &impl ConnectionTrait) -> AppResult<Vec<Found>> {
    let now = Utc::now();
    let day = today().to_string();
    let mut out = vec![];
    for r in q(db, "SELECT jsonb_build_object('id', id, 'area', area_id, 'due', due_on, 'status', status) AS j FROM maint_occurrences WHERE due_on < $1::date AND status IN ('Scheduled', 'Issued', 'Missing')", vec![day.clone().into()]).await? {
        let Some(id) = uuid(&r["id"]) else { continue };
        out.push(Found { rule: AlertRule::MissedInspection, record_id: id, window: String::new(), priority: Priority::P3, title: format!("Inspection due {} not done ({})", r["due"].as_str().unwrap_or(""), r["status"].as_str().unwrap_or("")), area_id: uuid(&r["area"]), link: "/maintenance/forms", since: now });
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
            out.push(Found { rule: AlertRule::UnacknowledgedConcern, record_id: id, window: String::new(), priority: p, title: format!("Not yet triaged: {title}"), area_id: uuid(&c["area"]), link: "/maintenance/concerns", since: ts(&c["at"]).unwrap_or(now) });
        }
        if let Some(t) = day_of(&c["target"]).filter(|t| *t < today()) {
            out.push(Found { rule: AlertRule::OverdueConcern, record_id: id, window: t.to_string(), priority: p, title: format!("Past its target date {t}: {title}"), area_id: uuid(&c["area"]), link: "/maintenance/concerns", since: now });
        }
    }
    let work = q(
        db,
        "SELECT jsonb_build_object('id', w.id, 'p', w.priority, 'status', w.status, 'title', w.title, 'area', w.area_id, 'done', w.completed_at, \
         'target', w.target_date, 'reopened', w.reopen_count, 'last', (SELECT max(at) FROM maint_work_events e WHERE e.work_order_id = w.id)) AS j \
         FROM maint_work_orders w WHERE w.status NOT IN ('Closed', 'Cancelled')",
        vec![],
    )
    .await?;
    for w in work {
        let Some(id) = uuid(&w["id"]) else { continue };
        let p = prio(w["p"].as_str().unwrap_or(""));
        let title = w["title"].as_str().unwrap_or("").to_string();
        let area = uuid(&w["area"]);
        let status = w["status"].as_str().unwrap_or("");
        let last = ts(&w["last"]);
        match status {
            "AwaitingVerification" => {
                if let Some(done) = ts(&w["done"]).filter(|d| *d < now - Duration::days(2)) {
                    out.push(Found { rule: AlertRule::UnverifiedWork, record_id: id, window: done.date_naive().to_string(), priority: Priority::P3, title: format!("Waiting for verification: {title}"), area_id: area, link: "/maintenance/work-orders", since: done });
                }
            }
            "AwaitingMaterials" | "AwaitingApproval" | "AwaitingContractor" => {
                if let Some(l) = last.filter(|l| *l < now - Duration::days(3)) {
                    out.push(Found { rule: AlertRule::AwaitingMaterials, record_id: id, window: l.date_naive().to_string(), priority: p, title: format!("Waiting for more than 3 days: {title}"), area_id: area, link: "/maintenance/work-orders", since: l });
                }
            }
            _ => {
                if let Some(l) = last.filter(|l| *l < now - Duration::days(7)) {
                    out.push(Found { rule: AlertRule::StaleWork, record_id: id, window: l.date_naive().to_string(), priority: p, title: format!("No progress for a week: {title}"), area_id: area, link: "/maintenance/work-orders", since: l });
                }
            }
        }
        if status != "AwaitingVerification" {
            if let Some(t) = day_of(&w["target"]).filter(|t| *t < today()) {
                out.push(Found { rule: AlertRule::OverdueWorkOrder, record_id: id, window: t.to_string(), priority: p, title: format!("Past its target date {t}: {title}"), area_id: area, link: "/maintenance/work-orders", since: now });
            }
        }
        if let Some(n) = w["reopened"].as_i64().filter(|n| *n > 0) {
            out.push(Found { rule: AlertRule::Recurrence, record_id: id, window: format!("reopened:{n}"), priority: p, title: format!("Reopened {n}\u{d7}: {title}"), area_id: area, link: "/maintenance/work-orders", since: now });
        }
    }
    // The same equipment with two or more concerns in 30 days (a duplicate or
    // not-a-defect concern is Cancelled and doesn't count).
    for r in q(
        db,
        "SELECT jsonb_build_object('asset', d.asset_id, 'n', count(*), 'latest', max(d.encoded_at), 'name', x.name, 'area', x.current_area_id) AS j \
         FROM maint_concern_details d JOIN assets x ON x.id = d.asset_id \
         WHERE d.asset_id IS NOT NULL AND d.status <> 'Cancelled' AND d.encoded_at > now() - interval '30 days' GROUP BY d.asset_id, x.name, x.current_area_id HAVING count(*) >= 2",
        vec![],
    )
    .await?
    {
        let Some(id) = uuid(&r["asset"]) else { continue };
        let latest = ts(&r["latest"]).map(|t| t.date_naive().to_string()).unwrap_or_default();
        out.push(Found { rule: AlertRule::Recurrence, record_id: id, window: format!("concerns:{latest}"), priority: Priority::P3, title: format!("{} concerns on {} in 30 days", r["n"], r["name"].as_str().unwrap_or("the same equipment")), area_id: uuid(&r["area"]), link: "/maintenance/equipment-care", since: now });
    }
    let soon = (today() + Duration::days(30)).to_string();
    for a in q(
        db,
        "SELECT jsonb_build_object('id', p.asset_id, 'name', x.name, 'area', x.current_area_id, 'svc', p.next_service_due, 'cert', p.certificate_expiry) AS j \
         FROM maint_asset_profiles p JOIN assets x ON x.id = p.asset_id WHERE NOT x.is_retired AND (p.next_service_due <= $1::date OR p.certificate_expiry <= $1::date)",
        vec![soon.into()],
    )
    .await?
    {
        let Some(id) = uuid(&a["id"]) else { continue };
        let name = a["name"].as_str().unwrap_or("").to_string();
        if let Some(d) = day_of(&a["svc"]).filter(|d| *d <= today() + Duration::days(7)) {
            out.push(Found { rule: AlertRule::ServiceDue, record_id: id, window: d.to_string(), priority: if d < today() { Priority::P2 } else { Priority::P3 }, title: format!("Service due {d}: {name}"), area_id: uuid(&a["area"]), link: "/maintenance/equipment-care", since: now });
        }
        if let Some(d) = day_of(&a["cert"]).filter(|d| *d <= today() + Duration::days(30)) {
            out.push(Found { rule: AlertRule::CertificateDue, record_id: id, window: d.to_string(), priority: if d < today() { Priority::P1 } else { Priority::P2 }, title: format!("Certificate expires {d}: {name}"), area_id: uuid(&a["area"]), link: "/maintenance/equipment-care", since: now });
        }
    }
    // Outside limits until a retest, or a later reading of the same values within limits.
    for r in q(
        db,
        "SELECT jsonb_build_object('id', r.id, 'name', x.name, 'area', x.current_area_id, 'at', r.taken_at, 'params', r.out_of_limit) AS j \
         FROM maint_readings r JOIN assets x ON x.id = r.asset_id \
         WHERE jsonb_array_length(r.out_of_limit) > 0 \
           AND NOT EXISTS (SELECT 1 FROM maint_readings t WHERE t.retest_of = r.id) \
           AND NOT EXISTS (SELECT 1 FROM maint_readings l WHERE l.asset_id = r.asset_id AND l.taken_at > r.taken_at \
                           AND jsonb_array_length(l.out_of_limit) = 0 AND l.\"values\" ?& ARRAY(SELECT jsonb_array_elements_text(r.out_of_limit)))",
        vec![],
    )
    .await?
    {
        let Some(id) = uuid(&r["id"]) else { continue };
        let params: Vec<String> = serde_json::from_value(r["params"].clone()).unwrap_or_default();
        out.push(Found { rule: AlertRule::OutOfLimitReading, record_id: id, window: String::new(), priority: Priority::P2, title: format!("{} outside limits ({}), no retest", r["name"].as_str().unwrap_or(""), params.join(", ")), area_id: uuid(&r["area"]), link: "/maintenance/equipment-care", since: ts(&r["at"]).unwrap_or(now) });
    }
    super::assets::mark_missed(db).await?;
    for o in q(
        db,
        "SELECT jsonb_build_object('id', o.id, 'title', p.title, 'area', p.area_id, 'due', o.due_on) AS j FROM maint_pm_occurrences o JOIN maint_pm_plans p ON p.id = o.plan_id WHERE o.status = 'Missed'",
        vec![],
    )
    .await?
    {
        let Some(id) = uuid(&o["id"]) else { continue };
        out.push(Found { rule: AlertRule::MissedPreventive, record_id: id, window: String::new(), priority: Priority::P3, title: format!("Missed preventive task due {}: {}", o["due"].as_str().unwrap_or(""), o["title"].as_str().unwrap_or("")), area_id: uuid(&o["area"]), link: "/maintenance/equipment-care", since: now });
    }
    for i in q(db, "SELECT jsonb_build_object('id', id, 'p', priority, 'num', number, 'area', area_id, 'at', occurred_at) AS j FROM maint_incidents WHERE status <> 'Closed' AND occurred_at < now() - interval '12 hours'", vec![]).await? {
        let Some(id) = uuid(&i["id"]) else { continue };
        out.push(Found { rule: AlertRule::OpenIncident, record_id: id, window: String::new(), priority: prio(i["p"].as_str().unwrap_or("")), title: format!("Incident {} still open", i["num"].as_str().unwrap_or("")), area_id: uuid(&i["area"]), link: "/maintenance/emergency", since: ts(&i["at"]).unwrap_or(now) });
    }
    // Tonight's posts with fewer people than the duty area needs. Personnel
    // records are encrypted at rest, so they are read through the workforce service.
    let night = duty_night(Local::now().naive_local());
    let schedule = super::incidents::schedule_for(db, night).await?;
    let mut filled: HashMap<String, i64> = HashMap::new();
    for a in schedule.as_ref().and_then(|s| s["assignments"].as_array()).cloned().unwrap_or_default() {
        *filled.entry(a["areaId"].as_str().unwrap_or("").to_string()).or_default() += 1;
    }
    for area in crate::services::workforce::list_records(db, "duty_areas").await? {
        let id = area["id"].as_str().unwrap_or("").to_string();
        let needed = area["workersNeeded"].as_i64().unwrap_or(1);
        let have = filled.get(&id).copied().unwrap_or(0);
        if have < needed {
            out.push(Found { rule: AlertRule::VacantDuty, record_id: Uuid::nil(), window: format!("{night}:{id}"), priority: Priority::P2, title: format!("{} has {have} of {needed} on duty tonight ({night})", area["name"].as_str().unwrap_or("A duty post")), area_id: None, link: "/operations", since: now });
        }
    }
    Ok(out)
}

/// Runs the rules, stores new alerts once, resolves cleared ones and raises
/// escalation levels. An alert whose condition comes back after it was
/// resolved is live again: its old acknowledgment and snooze no longer apply.
/// Rising to P1 cancels a snooze. Called by the scheduler and by "check now".
pub async fn sweep(state: &AppState) -> AppResult<String> {
    let targets = load_settings(&state.db).await?.maint_alert_targets;
    let txn = state.db.begin().await?;
    let (summary, changed) = sweep_in(&txn, &targets, Utc::now()).await?;
    txn.commit().await?;
    if changed {
        notify(state).await;
    }
    Ok(summary)
}

/// An alert found again: it is live, with the condition's current title,
/// priority and zone. Returns whether it woke (was resolved, or was snoozed
/// and is now P1), which needs a notice like a new alert.
fn seen_again(a: &mut MaintAlert, f: &Found, now: DateTime<Utc>) -> bool {
    let was_resolved = a.resolved_at.is_some();
    let woke = was_resolved || (f.priority == Priority::P1 && a.snoozed_until.is_some_and(|s| s > now));
    a.title = f.title.clone();
    a.priority = f.priority;
    a.area_id = f.area_id;
    a.last_seen_at = now;
    if was_resolved {
        a.acknowledged_by = None;
        a.acknowledged_at = None;
    }
    if was_resolved || f.priority == Priority::P1 {
        a.snoozed_until = None;
        a.snooze_reason = String::new();
        a.snoozed_by = None;
    }
    a.resolved_at = None;
    woke
}

/// The sweep inside the caller's transaction. Only alerts that change are
/// written with a new version; the ones found again unchanged only have
/// `last_seen_at` moved, in one statement. Returns the summary and whether
/// anything needs a notice.
async fn sweep_in(db: &impl ConnectionTrait, targets: &AlertTargets, now: DateTime<Utc>) -> AppResult<(String, bool)> {
    // One sweep at a time: the scheduler's and "check now" can overlap.
    db.execute(st("SELECT pg_advisory_xact_lock(444013)", vec![])).await?;
    let found = detect(db).await?;
    let keys: Vec<String> = found.iter().map(|f| format!("{:?}:{}:{}", f.rule, f.record_id, f.window)).collect();
    // Locked until commit, so an acknowledgment or snooze made meanwhile waits
    // instead of being written over by this sweep.
    let before: HashMap<String, MaintAlert> =
        rows::<MaintAlert>(db, "SELECT to_jsonb(x) AS j FROM maint_alerts x WHERE dedupe_key IN (SELECT jsonb_array_elements_text($1::jsonb)) FOR UPDATE", vec![json!(keys).into()])
            .await?
            .into_iter()
            .map(|a| (a.dedupe_key.clone(), a))
            .collect();
    let (mut fresh, mut woken, mut escalated) = (0u64, 0u64, 0u64);
    let mut after: Vec<MaintAlert> = vec![];
    let mut at: HashMap<&str, usize> = HashMap::new();
    for (f, key) in found.iter().zip(&keys) {
        if let Some(&i) = at.get(key.as_str()) {
            woken += seen_again(&mut after[i], f, now) as u64;
            continue;
        }
        let a = match before.get(key) {
            Some(b) => {
                let mut a = b.clone();
                woken += seen_again(&mut a, f, now) as u64;
                a
            }
            None => {
                fresh += 1;
                MaintAlert {
                    id: Uuid::new_v4(),
                    rule: f.rule,
                    record_id: f.record_id,
                    dedupe_key: key.clone(),
                    priority: f.priority,
                    title: f.title.clone(),
                    body: String::new(),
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
                    snoozed_by: None,
                    resolved_at: None,
                    version: 0,
                }
            }
        };
        at.insert(key.as_str(), after.len());
        after.push(a);
    }
    // Escalation from the alert's original age, while it is live and unacknowledged.
    for a in after.iter_mut().filter(|a| a.acknowledged_at.is_none() && a.is_live(now)) {
        let level = escalation_level(a.first_seen_at, now, targets.ack_within(a.priority));
        if level > a.escalation_level {
            a.escalation_level = level;
            a.escalated_at = Some(now);
            escalated += 1;
        }
    }
    let (mut new, mut unchanged) = (vec![], vec![]);
    for mut a in after {
        match before.get(&a.dedupe_key) {
            None => new.push(a),
            Some(b) => {
                let mut same = b.clone();
                same.last_seen_at = a.last_seen_at;
                if same == a {
                    unchanged.push(a.id);
                } else {
                    a.version = b.version + 1;
                    update(db, "maint_alerts", &a, None).await?;
                }
            }
        }
    }
    if !new.is_empty() {
        let j = serde_json::to_value(&new).map_err(internal)?;
        db.execute(st("INSERT INTO maint_alerts SELECT * FROM jsonb_populate_recordset(NULL::maint_alerts, $1::jsonb)", vec![j.into()])).await?;
        db.execute(st(
            "INSERT INTO maintenance_classifications (table_name, record_id, category, reason, classified_at) \
             SELECT 'maint_alerts', x.id, 'General', 'Existing General Maintenance paper workflow', now() FROM maint_alerts x \
             WHERE x.id IN (SELECT jsonb_array_elements_text($1::jsonb)::uuid) ON CONFLICT DO NOTHING",
            vec![json!(new.iter().map(|a| a.id).collect::<Vec<_>>()).into()],
        )).await?;
    }
    if !unchanged.is_empty() {
        db.execute(st("UPDATE maint_alerts SET last_seen_at = $2 WHERE id IN (SELECT jsonb_array_elements_text($1::jsonb)::uuid)", vec![json!(unchanged).into(), now.into()])).await?;
    }
    let resolved = db
        .execute(st(
            "UPDATE maint_alerts SET resolved_at = $2, version = version + 1 WHERE resolved_at IS NULL AND dedupe_key NOT IN (SELECT jsonb_array_elements_text($1::jsonb))",
            vec![json!(keys).into(), now.into()],
        ))
        .await?
        .rows_affected();
    let summary = format!("{} conditions; {fresh} new alerts, {resolved} resolved, {escalated} escalated.", found.len());
    Ok((summary, fresh + woken + resolved + escalated > 0))
}

/// Who may see an alert: incident alerts only with an incident permission; the rest by zone.
fn visible(user: &CurrentUser, scope: &Scope, a: &MaintAlert) -> bool {
    let perm_ok = a.rule != AlertRule::OpenIncident || sees_incidents(user);
    perm_ok && a.area_id.is_none_or(|area| scope.sees(area))
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    all: bool,
}

/// `visible()` in SQL, so the cap counts only alerts this person may see: alerts
/// without a zone stay, and incident alerts need an incident permission.
async fn list_rows(db: &impl ConnectionTrait, scope: &Scope, incidents: bool, all: bool, cap: i64) -> AppResult<Vec<MaintAlert>> {
    rows(
        db,
        "SELECT to_jsonb(x) AS j FROM maint_alerts x WHERE ($1 OR x.resolved_at IS NULL) AND ($2 OR x.rule <> 'OpenIncident') \
         AND ($3::jsonb IS NULL OR x.area_id IS NULL OR x.area_id IN (SELECT jsonb_array_elements_text($3::jsonb)::uuid)) \
         ORDER BY x.last_seen_at DESC, x.id DESC LIMIT $4",
        vec![all.into(), incidents.into(), scope.sql(), cap.into()],
    )
    .await
}

async fn list(State(state): State<AppState>, user: CurrentUser, Query(lq): Query<ListQuery>) -> AppResult<Json<Vec<MaintAlert>>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let cap = if lq.all { 500 } else { i64::MAX };
    let mut out: Vec<MaintAlert> = list_rows(&state.db, &scope, sees_incidents(&user), lq.all, cap).await?.into_iter().filter(|a| visible(&user, &scope, a)).collect();
    if !lq.all {
        out.sort_by(|a, b| (a.priority, std::cmp::Reverse(a.escalation_level), a.first_seen_at).cmp(&(b.priority, std::cmp::Reverse(b.escalation_level), b.first_seen_at)));
    }
    Ok(Json(out))
}

/// Critical alerts this person may see (P1, or escalated and not acknowledged).
/// The app shows them in every workspace, so switching to Construction never
/// hides them. People with only the incident permissions see incident alerts.
async fn critical(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<MaintAlert>>> {
    let incidents = sees_incidents(&user);
    let reader = READERS.iter().any(|p| user.0.can(*p));
    if user.0.role == UserRole::VipClient || !(incidents || reader) {
        return Err(AppError::forbidden("Maintenance alerts are internal to the office."));
    }
    let scope = Scope::load(&state.db, &user).await?;
    let now = Utc::now();
    let mut out: Vec<MaintAlert> = rows::<MaintAlert>(&state.db, "SELECT to_jsonb(x) AS j FROM maint_alerts x WHERE resolved_at IS NULL", vec![])
        .await?
        .into_iter()
        .filter(|a| a.is_critical(now) && visible(&user, &scope, a) && (reader || a.rule == AlertRule::OpenIncident))
        .collect();
    out.sort_by(|a, b| (a.priority, std::cmp::Reverse(a.escalation_level)).cmp(&(b.priority, std::cmp::Reverse(b.escalation_level))));
    Ok(Json(out))
}

async fn sweep_now(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    office_only(&user)?;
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
    if a.priority == Priority::P1 {
        need(&user, if matches!(a.rule, AlertRule::OpenIncident | AlertRule::VacantDuty) { Permission::ManageIncidents } else { Permission::ManageIssues })?;
    }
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
    a.snoozed_by = Some(user.0.id);
    a.version += 1;
    update(&txn, "maint_alerts", &a, None).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(a))
}

// ------------------------------------------------------------------ dashboard and snapshots

/// The counts, limited to what the scope can see. "In period" counts cover
/// the days from `from` to `to`. Incident counts only when `incidents`.
pub(crate) async fn stats(db: &impl ConnectionTrait, scope: &Scope, from: NaiveDate, to: NaiveDate, incidents: bool) -> AppResult<MaintStats> {
    let day = today();
    let now = Utc::now();
    let sees = |v: &Value| uuid(v).is_none_or(|a| scope.sees(a));
    let local_day = |v: &Value| ts(v).map(|t| t.with_timezone(&Local).date_naive());
    let in_period = |d: Option<NaiveDate>| d.is_some_and(|d| d >= from && d <= to);
    let mut s = MaintStats::default();

    // Inspections due in the period (not-applicable ones don't count).
    for o in q(
        db,
        "SELECT jsonb_build_object('status', o.status, 'due', o.due_on, 'area', o.area_id, \
           'items', (SELECT jsonb_array_length(t.items) FROM maint_templates t WHERE t.id = o.template_id), \
           'answered', (SELECT count(*) FROM maint_inspection_answers a WHERE a.result <> 'NotInspected' AND a.inspection_id = \
                          (SELECT i.id FROM maint_inspections i WHERE i.occurrence_id = o.id ORDER BY i.revision DESC LIMIT 1)), \
           'defects', (SELECT count(*) FROM maint_inspection_answers a WHERE a.result = 'Defect' AND a.inspection_id = \
                          (SELECT i.id FROM maint_inspections i WHERE i.occurrence_id = o.id ORDER BY i.revision DESC LIMIT 1))) AS j \
         FROM maint_occurrences o WHERE o.due_on BETWEEN $1::date AND $2::date AND o.status <> 'Excepted'",
        vec![from.to_string().into(), to.to_string().into()],
    )
    .await?
    {
        if !sees(&o["area"]) {
            continue;
        }
        s.inspections_due += 1;
        match o["status"].as_str() {
            Some("Encoded") => {
                if o["answered"].as_i64().unwrap_or(0) >= o["items"].as_i64().unwrap_or(0) {
                    s.inspections_encoded += 1;
                } else {
                    s.inspections_partial += 1;
                }
                s.defects_found += o["defects"].as_i64().unwrap_or(0);
            }
            Some("Scheduled" | "Issued" | "Missing") if day_of(&o["due"]).is_some_and(|d| d < day) => s.inspections_missed += 1,
            _ => s.inspections_pending += 1,
        }
    }

    // Concerns.
    for c in q(
        db,
        "SELECT jsonb_build_object('p', d.priority, 'status', d.status, 'target', d.target_date, 'closed', d.closed_at, 'area', a.area_id, \
           'since', COALESCE(d.discovered_at, d.encoded_at), 'owner_queue', a.work_item_id IS NOT NULL AND a.resolved_at IS NULL) AS j \
         FROM maint_concern_details d JOIN decision_alerts a ON a.id = d.issue_id",
        vec![],
    )
    .await?
    {
        if !sees(&c["area"]) {
            continue;
        }
        if !matches!(c["status"].as_str(), Some("Closed" | "Cancelled")) {
            let i = Priority::ALL.iter().position(|p| Some(p.as_str()) == c["p"].as_str()).unwrap_or(2);
            s.concerns_open[i] += 1;
            if day_of(&c["target"]).is_some_and(|t| t < day) {
                s.concerns_overdue += 1;
            }
            if let Some(since) = ts(&c["since"]) {
                s.concerns_aged_7 += (now - since > Duration::days(7)) as i64;
                s.concerns_aged_30 += (now - since > Duration::days(30)) as i64;
            }
            s.decisions_waiting_owner += (c["owner_queue"] == true) as i64;
        } else if in_period(local_day(&c["closed"])) {
            s.concerns_closed_in_period += 1;
        }
    }

    // Work orders, recorded work and verification.
    for w in q(db, "SELECT jsonb_build_object('status', status, 'closed', closed_at, 'area', area_id) AS j FROM maint_work_orders", vec![]).await? {
        if !sees(&w["area"]) {
            continue;
        }
        match w["status"].as_str() {
            Some("Closed") => s.work_closed_in_period += in_period(local_day(&w["closed"])) as i64,
            Some("Cancelled") => {}
            Some("AwaitingVerification") => {
                s.work_open += 1;
                s.work_awaiting_verification += 1;
            }
            _ => s.work_open += 1,
        }
    }
    let mut people = HashSet::new();
    for l in q(
        db,
        "SELECT jsonb_build_object('worker', l.worker_id, 'start', l.started_at, 'end', l.ended_at, 'area', w.area_id) AS j \
         FROM maint_work_logs l JOIN maint_work_orders w ON w.id = l.work_order_id WHERE l.started_at >= $1 AND l.started_at < $2",
        vec![local_start(from).into(), local_start(to + Duration::days(1)).into()],
    )
    .await?
    {
        if !sees(&l["area"]) {
            continue;
        }
        s.contributions_in_period += 1;
        if let (Some(a), Some(b)) = (ts(&l["start"]), ts(&l["end"])) {
            s.contribution_hours_in_period += (b - a).num_minutes().max(0) as f64 / 60.0;
        }
        people.insert(l["worker"].as_str().unwrap_or("").to_string());
    }
    s.contributors_in_period = people.len() as i64;
    for v in q(db, "SELECT jsonb_build_object('passed', v.passed, 'at', v.recorded_at, 'area', w.area_id) AS j FROM maint_verifications v JOIN maint_work_orders w ON w.id = v.work_order_id", vec![]).await? {
        if sees(&v["area"]) && in_period(local_day(&v["at"])) {
            if v["passed"] == true {
                s.verifications_passed_in_period += 1;
            } else {
                s.verifications_failed_in_period += 1;
            }
        }
    }

    // Preventive maintenance.
    for o in q(
        db,
        "SELECT jsonb_build_object('status', o.status, 'due', o.due_on, 'window_end', o.window_end, 'done', o.done_at, 'area', p.area_id) AS j \
         FROM maint_pm_occurrences o JOIN maint_pm_plans p ON p.id = o.plan_id",
        vec![],
    )
    .await?
    {
        if !sees(&o["area"]) {
            continue;
        }
        let due = day_of(&o["due"]);
        let status = o["status"].as_str().unwrap_or("");
        s.pm_due += (status == "Due" && due.is_some_and(|d| d <= day)) as i64;
        s.pm_missed += (status == "Missed") as i64;
        if in_period(due) {
            s.pm_due_in_period += 1;
            let on_time = status == "Done" && local_day(&o["done"]).zip(day_of(&o["window_end"])).is_some_and(|(d, w)| d <= w);
            s.pm_done_on_time_in_period += on_time as i64;
        }
        s.pm_done_in_period += (status == "Done" && in_period(local_day(&o["done"]))) as i64;
    }

    // Equipment.
    for r in q(db, "SELECT jsonb_build_object('at', r.taken_at, 'area', x.current_area_id) AS j FROM maint_readings r JOIN assets x ON x.id = r.asset_id WHERE jsonb_array_length(r.out_of_limit) > 0", vec![]).await? {
        s.readings_out_of_limit_in_period += (sees(&r["area"]) && in_period(local_day(&r["at"]))) as i64;
    }
    for a in q(
        db,
        "SELECT jsonb_build_object('area', x.current_area_id, 'oos', p.out_of_service, 'svc', p.next_service_due, 'cert', p.certificate_expiry) AS j \
         FROM maint_asset_profiles p JOIN assets x ON x.id = p.asset_id WHERE NOT x.is_retired",
        vec![],
    )
    .await?
    {
        if !sees(&a["area"]) {
            continue;
        }
        s.equipment_out_of_service += (a["oos"] == true) as i64;
        s.service_due_7d += day_of(&a["svc"]).is_some_and(|d| d <= day + Duration::days(7)) as i64;
        s.certificates_expiring_30d += day_of(&a["cert"]).is_some_and(|d| d <= day + Duration::days(30)) as i64;
    }

    // Incidents: restricted.
    if incidents {
        let (mut open, mut period) = (0, 0);
        for i in q(db, "SELECT jsonb_build_object('status', status, 'night', duty_date, 'area', area_id) AS j FROM maint_incidents", vec![]).await? {
            if sees(&i["area"]) {
                open += (i["status"] != "Closed") as i64;
                period += in_period(day_of(&i["night"])) as i64;
            }
        }
        s.incidents_open = Some(open);
        s.incidents_in_period = Some(period);
    }

    // Alerts. The incident share is kept as well, so a report can leave it out
    // for people without an incident permission.
    for a in rows::<MaintAlert>(db, "SELECT to_jsonb(x) AS j FROM maint_alerts x WHERE resolved_at IS NULL", vec![]).await? {
        if a.is_live(now) && a.area_id.is_none_or(|x| scope.sees(x)) && (incidents || a.rule != AlertRule::OpenIncident) {
            let escalated = (a.escalation_level > 0 && a.acknowledged_at.is_none()) as i64;
            s.alerts_live += 1;
            s.alerts_escalated += escalated;
            if a.rule == AlertRule::OpenIncident {
                *s.incident_alerts_live.get_or_insert(0) += 1;
                *s.incident_alerts_escalated.get_or_insert(0) += escalated;
            }
        }
    }
    Ok(s)
}

/// The last seven days, live, for the Alerts & reports page.
async fn dashboard(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<MaintStats>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    Ok(Json(stats(&state.db, &scope, today() - Duration::days(6), today(), sees_incidents(&user)).await?))
}

/// The zone a record counts in, if this person may see it.
fn zone_at<'a>(by: &'a mut HashMap<Uuid, ZoneLoad>, scope: &Scope, area: &Value) -> Option<&'a mut ZoneLoad> {
    let a = uuid(area).filter(|a| scope.sees(*a))?;
    Some(by.entry(a).or_insert_with(|| ZoneLoad { area_id: a, ..Default::default() }))
}

/// The Maintenance dashboard: every live zone in reach (and any other zone in
/// reach that still has open work), each with today's monitor and its own open
/// concerns, repairs and inspection rounds.
async fn zone_board(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<MaintBoard>> {
    need_any(&user, READERS)?;
    let db = &state.db;
    let scope = Scope::load(db, &user).await?;
    let day = today();
    let mut by: HashMap<Uuid, ZoneLoad> = scope
        .areas
        .iter()
        .filter(|a| scope.sees(a.id) && crate::services::workforce_zones::active(&scope.areas, a.id))
        .map(|a| (a.id, ZoneLoad { area_id: a.id, ..Default::default() }))
        .collect();

    let concerns = "SELECT jsonb_build_object('p', d.priority, 'target', d.target_date, 'area', a.area_id) AS j \
                    FROM maint_concern_details d JOIN decision_alerts a ON a.id = d.issue_id WHERE d.status NOT IN ('Closed', 'Cancelled')";
    for c in q(db, concerns, vec![]).await? {
        if let Some(z) = zone_at(&mut by, &scope, &c["area"]) {
            z.concerns[Priority::ALL.iter().position(|p| Some(p.as_str()) == c["p"].as_str()).unwrap_or(2)] += 1;
            z.overdue += day_of(&c["target"]).is_some_and(|t| t < day) as i64;
        }
    }
    let work = "SELECT jsonb_build_object('status', status, 'target', target_date, 'area', area_id) AS j FROM maint_work_orders WHERE status NOT IN ('Closed', 'Cancelled')";
    for w in q(db, work, vec![]).await? {
        if let Some(z) = zone_at(&mut by, &scope, &w["area"]) {
            let status = serde_json::from_value::<shared::maintenance::WorkStatus>(w["status"].clone()).ok();
            if let Some(i) = REPAIR_STAGES.iter().position(|s| Some(*s) == status) {
                z.repairs[i] += 1;
            }
            z.overdue += day_of(&w["target"]).is_some_and(|t| t < day) as i64;
        }
    }
    // Today's rounds, and forms from the six days before that never came back.
    let rounds = "SELECT jsonb_build_object('status', status, 'due', due_on, 'area', area_id) AS j FROM maint_occurrences \
                  WHERE status <> 'Excepted' AND due_on BETWEEN $1::date AND $2::date";
    for o in q(db, rounds, vec![(day - Duration::days(6)).to_string().into(), day.to_string().into()]).await? {
        let back = matches!(o["status"].as_str(), Some("Returned" | "Encoded"));
        let Some(due) = day_of(&o["due"]) else { continue };
        if let Some(z) = zone_at(&mut by, &scope, &o["area"]) {
            if due == day {
                z.due_today += 1;
                z.back_today += back as i64;
            } else if !back {
                z.missing += 1;
            }
        }
    }
    let last = "SELECT jsonb_build_object('area', area_id, 'day', max(due_on)) AS j FROM maint_occurrences \
                WHERE status IN ('Returned', 'Encoded') AND due_on <= $1::date GROUP BY area_id";
    for r in q(db, last, vec![day.to_string().into()]).await? {
        if let Some(z) = uuid(&r["area"]).and_then(|a| by.get_mut(&a)) {
            z.last_inspected = day_of(&r["day"]);
        }
    }
    // The latest revision of each encoding waiting for someone else's review.
    let review = "SELECT jsonb_build_object('area', x.area_id) AS j FROM maint_inspections x \
                  WHERE x.status = 'Submitted' AND NOT EXISTS (SELECT 1 FROM maint_inspections n WHERE n.supersedes = x.id)";
    for i in q(db, review, vec![]).await? {
        if let Some(z) = zone_at(&mut by, &scope, &i["area"]) {
            z.to_review += 1;
        }
    }

    let monitors: Vec<shared::maintenance::MonitorAssignment> = rows(db, "SELECT to_jsonb(x) AS j FROM maint_monitor_assignments x", vec![]).await?;
    let mut zones: Vec<ZoneLoad> = by
        .into_values()
        .map(|mut z| {
            let area = scope.areas.iter().find(|a| a.id == z.area_id);
            z.name = area.map(|a| a.name.clone()).unwrap_or_else(|| "(zone removed)".into());
            z.parent_id = area.and_then(|a| a.parent_id);
            z.monitor = super::foundation::primary_on(&monitors, z.area_id, day).first().map(|m| m.worker_id);
            z
        })
        .collect();
    zones.sort_by(|a, b| a.name.cmp(&b.name));

    // Incidents: restricted.
    let incidents_open = if sees_incidents(&user) {
        let open = q(db, "SELECT jsonb_build_object('area', area_id) AS j FROM maint_incidents WHERE status <> 'Closed'", vec![]).await?;
        Some(open.iter().filter(|i| uuid(&i["area"]).is_none_or(|a| scope.sees(a))).count() as i64)
    } else {
        None
    };
    Ok(Json(MaintBoard { zones, incidents_open }))
}

async fn latest(db: &impl ConnectionTrait, kind: SnapshotKind, key: &str) -> AppResult<Option<ReportSnapshot>> {
    row(db, "SELECT to_jsonb(x) AS j FROM maint_report_snapshots x WHERE kind = $1 AND period_key = $2 ORDER BY revision DESC LIMIT 1", vec![format!("{kind:?}").into(), key.into()]).await
}

/// Freezes the estate-wide counts for the run of `kind` on `day`. The
/// scheduler (`by` None) takes each period once; a person taking it again makes
/// a new revision with its reason, and earlier revisions are kept.
pub(crate) async fn take_snapshot(state: &AppState, kind: SnapshotKind, day: NaiveDate, by: Option<Uuid>, reason: &str) -> AppResult<ReportSnapshot> {
    let scope = Scope { areas: all_areas(&state.db).await?, allowed: None };
    let key = kind.period_key(day);
    let (from, to) = kind.period(day);
    let txn = state.db.begin().await?;
    // One taker per period at a time.
    txn.query_one(st("SELECT pg_advisory_xact_lock(hashtext($1)) AS j", vec![format!("maint-snapshot:{kind:?}:{key}").into()])).await?;
    let prev = latest(&txn, kind, &key).await?;
    if let Some(p) = &prev {
        if by.is_none() {
            return Ok(p.clone());
        }
        if reason.trim().is_empty() {
            return Err(AppError::Conflict(format!("This report is already taken (revision {}). Give the reason to take a revision.", p.revision)));
        }
    }
    let snap = ReportSnapshot {
        id: Uuid::new_v4(),
        kind,
        period_key: key,
        period_start: from,
        period_end: Some(to),
        taken_at: Utc::now(),
        stats: stats(&txn, &scope, from, to, true).await?,
        taken_by: by,
        revision: prev.as_ref().map(|p| p.revision + 1).unwrap_or(1),
        revision_reason: reason.trim().into(),
        confidentiality: CONFIDENTIALITY.into(),
        approved_by: None,
        approved_at: None,
    };
    super::insert(&txn, "maint_report_snapshots", &snap).await?;
    txn.commit().await?;
    notify(state).await;
    Ok(snap)
}

/// Each minute: today's reports whose time has come, once. If the server
/// was down at that time, the report is taken as soon as it is back, and says
/// so; the same goes for each kind's run before today.
pub async fn scheduled_snapshots(state: &AppState) {
    let now = Local::now();
    let day = now.date_naive();
    for kind in SnapshotKind::ALL {
        let (h, m) = kind.scheduled_time();
        let Some(at) = NaiveTime::from_hms_opt(h, m, 0) else { continue };
        let late = format!("Taken late at {} (the scheduler wasn't running at {h:02}:{m:02}).", now.format("%H:%M"));
        // The run before today, only once this kind has a report for an earlier
        // period, so switching the module on never fills in days before it was on.
        let prev = kind.previous_run(day);
        let missed = count(
            &state.db,
            "SELECT count(*) AS n FROM maint_report_snapshots WHERE kind = $1 AND period_start < $2::date \
             AND NOT EXISTS (SELECT 1 FROM maint_report_snapshots WHERE kind = $1 AND period_key = $3)",
            vec![format!("{kind:?}").into(), kind.period(prev).0.to_string().into(), kind.period_key(prev).into()],
        )
        .await;
        match missed {
            Ok(n) if n > 0 => take_scheduled(state, kind, prev, &late).await,
            Ok(_) => {}
            Err(e) => tracing::warn!(error = %e, "maintenance snapshot check failed"),
        }
        if !kind.runs_on(day) || now.time() < at {
            continue;
        }
        match latest(&state.db, kind, &kind.period_key(day)).await {
            Ok(Some(_)) => continue,
            Ok(None) => {}
            Err(e) => {
                tracing::warn!(error = %e, "maintenance snapshot check failed");
                continue;
            }
        }
        let note = if now.time() > at + Duration::minutes(10) { late } else { String::new() };
        take_scheduled(state, kind, day, &note).await;
    }
}

/// Takes a scheduled report (a period already taken is left as it is) and logs it.
async fn take_scheduled(state: &AppState, kind: SnapshotKind, day: NaiveDate, note: &str) {
    match take_snapshot(state, kind, day, None, note).await {
        Ok(s) => tracing::info!(kind = ?s.kind, period = %s.period_key, "maintenance snapshot saved"),
        Err(e) => tracing::warn!(error = %e, "maintenance snapshot failed"),
    }
}

/// Snapshots are estate-wide, so zone-limited monitors don't read them.
fn office_only(user: &CurrentUser) -> AppResult<()> {
    need(user, Permission::ViewMaintenance)?;
    if user.0.role.zone_scoped() {
        return Err(AppError::forbidden("Estate-wide reports are for the office."));
    }
    Ok(())
}

/// Incident counts are restricted: hidden from people without an incident
/// permission, and incident alerts are taken out of their alert counts.
fn redact(user: &CurrentUser, mut s: ReportSnapshot) -> ReportSnapshot {
    if !sees_incidents(user) {
        s.stats.hide_incidents();
    }
    s
}

async fn list_snapshots(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<ReportSnapshot>>> {
    office_only(&user)?;
    let all: Vec<ReportSnapshot> = rows(&state.db, "SELECT to_jsonb(x) AS j FROM maint_report_snapshots x ORDER BY taken_at DESC LIMIT 200", vec![]).await?;
    Ok(Json(all.into_iter().map(|s| redact(&user, s)).collect()))
}

async fn snapshot_by_id(db: &impl ConnectionTrait, id: Uuid) -> AppResult<ReportSnapshot> {
    row(db, "SELECT to_jsonb(x) AS j FROM maint_report_snapshots x WHERE id = $1", vec![id.into()]).await?.ok_or_else(|| AppError::not_found("snapshot"))
}

async fn snapshot(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<ReportSnapshot>> {
    office_only(&user)?;
    Ok(Json(redact(&user, snapshot_by_id(&state.db, id).await?)))
}

#[derive(Deserialize)]
struct TakeRequest {
    kind: SnapshotKind,
    #[serde(default)]
    day: Option<NaiveDate>,
    #[serde(default)]
    reason: String,
}

/// The office takes a report now: a missed one for an earlier day, or a
/// revision (with the reason) when late data changed a period already reported.
/// A day's 06:00 or 18:00 report can't be taken before its time (it would
/// freeze a period that isn't over).
async fn take_now(State(state): State<AppState>, user: CurrentUser, Json(req): Json<TakeRequest>) -> AppResult<Json<ReportSnapshot>> {
    office_only(&user)?;
    let day = req.day.unwrap_or_else(today);
    if day > today() {
        return Err(AppError::bad("A report can't be taken for a future day."));
    }
    let (h, m) = req.kind.scheduled_time();
    if day == today() && matches!(req.kind, SnapshotKind::Morning | SnapshotKind::Evening) && Local::now().time() < NaiveTime::from_hms_opt(h, m, 0).unwrap_or_default() {
        return Err(AppError::bad(format!("Today's {} report is taken at {h:02}:{m:02}; it can't be taken before then.", req.kind.label())));
    }
    Ok(Json(redact(&user, take_snapshot(&state, req.kind, day, Some(user.0.id), &req.reason).await?)))
}

/// Approval by someone other than the person who took it.
async fn approve(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<ReportSnapshot>> {
    office_only(&user)?;
    let s = snapshot_by_id(&state.db, id).await?;
    if s.approved_at.is_some() {
        return Err(AppError::Conflict("This report is already approved.".into()));
    }
    if s.taken_by == Some(user.0.id) {
        return Err(AppError::forbidden("You took this report. Someone else approves it."));
    }
    state
        .db
        .execute(st("UPDATE maint_report_snapshots SET approved_by = $2, approved_at = now() WHERE id = $1 AND approved_at IS NULL", vec![id.into(), user.0.id.into()]))
        .await?;
    notify(&state).await;
    Ok(Json(redact(&user, snapshot_by_id(&state.db, id).await?)))
}

fn cell(v: &str) -> String {
    // Text that a spreadsheet would read as a formula is kept as text (a
    // leading tab or carriage return can hide the formula character after it).
    let v = if v.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{v}") } else { v.to_string() };
    if v.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v
    }
}

/// The report as CSV, with its header and how each figure is worked out.
async fn csv(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Response> {
    office_only(&user)?;
    let s = redact(&user, snapshot_by_id(&state.db, id).await?);
    let mut out = String::from("Field,Value\n");
    let mut line = |k: &str, v: String| out.push_str(&format!("{},{}\n", cell(k), cell(&v)));
    line("Report", format!("Maintenance {}", s.kind.label()));
    line("Period", format!("{} ({} to {})", s.period_key, s.period_start, s.period_end.map(|d| d.to_string()).unwrap_or_default()));
    line("Revision", if s.revision_reason.is_empty() { s.revision.to_string() } else { format!("{} ({})", s.revision, s.revision_reason) });
    line("Taken", s.taken_at.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string());
    line("Approved", s.approved_at.map(|t| t.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string()).unwrap_or_else(|| "Not yet".into()));
    line("Confidentiality", s.confidentiality.clone());
    for (k, v) in s.stats.rows() {
        line(k, v);
    }
    for (k, v) in KPI_NOTES {
        line(&format!("How it is worked out: {k}"), v.into());
    }
    let name = format!("maintenance-{}-r{}.csv", s.period_key.replace([' ', ':'], "-"), s.revision);
    Ok(([(header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\""))], out).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_cells_keep_formulas_as_text_and_quote_line_breaks() {
        assert_eq!(cell("=SUM(A1:A9)"), "'=SUM(A1:A9)");
        assert_eq!(cell("-5"), "'-5");
        assert_eq!(cell("@cmd"), "'@cmd");
        assert_eq!(cell("\t=1+1"), "'\t=1+1");
        assert_eq!(cell("\r=1+1"), "\"'\r=1+1\"");
        assert_eq!(cell("a\rb"), "\"a\rb\"");
        assert_eq!(cell("a\nb"), "\"a\nb\"");
        assert_eq!(cell("say \"hi\", then"), "\"say \"\"hi\"\", then\"");
        assert_eq!(cell("Pool 3"), "Pool 3");
    }

    /// Newer alerts in other zones must not push a zone-limited reader's older ones
    /// (or the area-less ones) out of the cap, and incident alerts need the permission.
    #[tokio::test]
    async fn the_zone_and_permission_filters_apply_before_the_cap() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let (mine, other) = (Uuid::new_v4(), Uuid::new_v4());
        let ins = |rule: &str, area: &str, n: i32, age: i32| format!(
            "INSERT INTO maint_alerts (id, rule, record_id, dedupe_key, priority, title, area_id, first_seen_at, last_seen_at) \
             SELECT gen_random_uuid(), '{rule}', gen_random_uuid(), gen_random_uuid()::text, 'P3', 'Test', {area}, now(), now() - interval '{age} minutes' - g * interval '1 second' \
             FROM generate_series(1, {n}) g"
        );
        txn.execute_unprepared(&ins("StaleWork", &format!("'{other}'"), 520, 10)).await.unwrap();
        txn.execute_unprepared(&ins("StaleWork", &format!("'{mine}'"), 3, 1000)).await.unwrap();
        txn.execute_unprepared(&ins("StaleWork", "NULL", 1, 1000)).await.unwrap();
        txn.execute_unprepared(&ins("OpenIncident", &format!("'{mine}'"), 1, 1000)).await.unwrap();
        let scope = Scope { areas: vec![], allowed: Some([mine].into()) };
        let plain = list_rows(&txn, &scope, false, true, 500).await.unwrap();
        let with_incidents = list_rows(&txn, &scope, true, true, 500).await.unwrap();
        txn.rollback().await.unwrap();
        assert_eq!(plain.len(), 4, "the zone's alerts and the area-less one, no incident alert");
        assert!(plain.iter().any(|a| a.area_id.is_none()) && plain.iter().all(|a| a.rule != AlertRule::OpenIncident));
        assert_eq!(with_incidents.len(), 5);
    }

    /// A second sweep that finds the same conditions creates, resolves and
    /// escalates nothing, and leaves every alert's version as it was.
    #[tokio::test]
    async fn a_second_sweep_with_nothing_new_changes_no_alert() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        // Personnel records are sealed with the server's key, which unit tests don't hold.
        txn.execute_unprepared("DELETE FROM workforce_records WHERE collection IN ('duty_schedules', 'duty_areas')").await.unwrap();
        // A condition of its own: an assigned work order past its target date.
        let wo = Uuid::new_v4();
        txn.execute_unprepared(&format!(
            "INSERT INTO maint_work_orders (id, wo_number, title, priority, status, area_id, target_date) \
             VALUES ('{wo}', 'TEST-{wo}', 'Sweep test', 'P3', 'Assigned', '{}', current_date - 3)",
            Uuid::new_v4()
        ))
        .await
        .unwrap();
        let targets = load_settings(&txn).await.unwrap().maint_alert_targets;
        let now = Utc::now();
        let all = "SELECT to_jsonb(x) AS j FROM maint_alerts x ORDER BY dedupe_key";
        sweep_in(&txn, &targets, now).await.unwrap();
        let first: Vec<MaintAlert> = rows(&txn, all, vec![]).await.unwrap();
        let (summary, changed) = sweep_in(&txn, &targets, now).await.unwrap();
        let second: Vec<MaintAlert> = rows(&txn, all, vec![]).await.unwrap();
        txn.rollback().await.unwrap();
        assert!(first.iter().any(|a| a.record_id == wo && a.rule == AlertRule::OverdueWorkOrder && a.resolved_at.is_none()));
        assert!(summary.ends_with(" 0 new alerts, 0 resolved, 0 escalated."), "{summary}");
        assert!(!changed);
        let versions = |list: &[MaintAlert]| list.iter().map(|a| (a.dedupe_key.clone(), a.version, a.resolved_at.is_none())).collect::<Vec<_>>();
        assert_eq!(versions(&first), versions(&second));
    }
}
