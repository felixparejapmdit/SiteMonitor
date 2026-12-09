//! Residential alerts (Phase 11): the idempotent sweep and the predicates the dashboard shares with it.
//!
//! Separate from `maint_alerts` (General Maintenance is untouched). The sweep finds the conditions that hold
//! right now (Manila dates; local midnight is the boundary), then for each key: creates the alert, keeps an
//! Open, Acknowledged or Assigned one, or reopens a Resolved or Verified one whose condition returned. It never
//! resolves anything: a person does, and acknowledging never resolves. Evidence holds ids and dates, no personal text.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use sea_orm::ConnectionTrait;
use serde::Deserialize;
use serde_json::{json, Value};
use shared::residential::{manila_today, EOL_WARNING_DAYS, PERMISSION_LOOKAHEAD_DAYS, REPLACEMENT_DECISION_DAYS, REPLACEMENT_PROGRESS_DAYS};
use shared::residential_assets::{eol_state, followup_overdue, permission_window, replacement_stalled, EolState, ReplacementStage};
use shared::residential_work::*;
use uuid::Uuid;

use crate::error::AppResult;
use crate::routes::maint::residential_access::has_current_access;
use crate::routes::maint::{count, rows, st};

/// A plan that still needs a person: not done, not converted to a work order, no confirmed match.
/// One predicate for the overview count, its list, the report and the alert (alias `r`).
pub const PLAN_UNRESOLVED: &str = "NOT (lower(coalesce(r.status, '')) IN ('done', 'completed', 'complete', 'closed')) AND r.converted_at IS NULL \
    AND NOT EXISTS (SELECT 1 FROM res_plan_matches pm WHERE pm.plan_id = r.id AND pm.status = 'Confirmed')";

/// A checklist task that is done (alias `t`).
pub const TASK_DONE: &str = "lower(coalesce(t.status, '')) IN ('done', 'completed', 'complete')";

/// A monitoring observation that proves the place was checked and fine (aliases `o` for the observation, `d` for
/// its definition): the SQL twin of `shared::residential_work::counts_as_evidence`.
pub const EVIDENCE: &str = "(o.result_kind = 'Observation' OR (o.result_kind = 'PassFail' AND o.passed IS TRUE) \
    OR (o.result_kind = 'Numeric' AND (d.range_min IS NULL OR o.value >= d.range_min) AND (d.range_max IS NULL OR o.value <= d.range_max)))";

/// Equipment the import calls "Needs Repair" with no open linked work (alias `r`): linked through an asset event or a finding,
/// open meaning an unfinished native order or an imported order that was still open.
pub const NEEDS_REPAIR: &str = "(lower(btrim(coalesce(r.status, ''))) = 'needs repair' AND NOT EXISTS (SELECT 1 FROM res_work_orders w WHERE (w.lifecycle NOT IN ('Verified', 'Closed') OR w.import_status = 'historical_open') \
    AND (w.id IN (SELECT ev.work_order_id FROM res_asset_events ev WHERE ev.equipment_id = r.id) OR w.id IN (SELECT f.work_order_id FROM res_findings f WHERE f.equipment_id = r.id))))";

/// The alerts that still need someone (the SQL twin of `AlertLifecycle::is_open`).
pub const ALERT_OPEN: &str = "('Open', 'Acknowledged', 'Assigned')";

/// Seeds the suggested checks as proposals when the catalogue is empty (a fresh table, or after Clear data).
pub async fn ensure_catalog(db: &impl ConnectionTrait) -> AppResult<()> {
    if count(db, "SELECT count(*) AS n FROM res_check_catalog", vec![]).await? > 0 {
        return Ok(());
    }
    for (key, label, description, trigger) in SUGGESTED_CHECKS {
        db.execute(st(
            "INSERT INTO res_check_catalog (key, label, description, event_trigger, proposed, active) VALUES ($1, $2, $3, $4, true, true) ON CONFLICT (key) DO NOTHING",
            vec![(*key).into(), (*label).into(), (*description).into(), trigger.map(str::to_string).into()],
        ))
        .await?;
    }
    Ok(())
}

/// A condition that holds right now.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub rule: AlertRule,
    pub entity: &'static str,
    pub entity_id: Uuid,
    pub occurrence: String,
    pub zone_id: Option<Uuid>,
    pub severity: AlertSeverity,
    pub due_at: Option<DateTime<Utc>>,
    pub evidence: Value,
    pub next_action: String,
}

#[derive(Deserialize)]
struct Hit {
    id: Uuid,
    zone_id: Option<Uuid>,
    date: Option<NaiveDate>,
}

#[derive(Deserialize)]
struct AgingHit {
    zone_id: Uuid,
    warning: Option<i32>,
    overdue: Option<i32>,
    last: Option<NaiveDate>,
}

fn hit_sql(from: &str, filter: &str) -> String {
    format!("SELECT jsonb_build_object('id', r.id, 'zone_id', {zone}, 'date', {date}) AS j FROM {from} WHERE {filter}", zone = zone_col(from), date = date_col(from))
}

fn zone_col(from: &str) -> &'static str {
    // A reminder has no zone of its own: it is the zone of its order.
    if from.starts_with("res_reminders") { "o.zone_id" } else { "r.zone_id" }
}

fn date_col(from: &str) -> &'static str {
    if from.starts_with("res_planned_tasks") || from.starts_with("res_work_orders") {
        "r.scheduled_date"
    } else if from.starts_with("res_monitoring_definitions") {
        "r.next_due"
    } else if from.starts_with("res_reminders") {
        "(r.fire_at AT TIME ZONE 'Asia/Manila')::date"
    } else {
        "NULL::date"
    }
}

/// Every condition that holds at `now`, one list per rule.
pub async fn candidates(db: &impl ConnectionTrait, now: DateTime<Utc>) -> AppResult<Vec<Candidate>> {
    let today = manila_today(now);
    let mut out = vec![];
    let mut add = |rule: AlertRule, entity: &'static str, h: &Hit, occurrence: String, severity: AlertSeverity, due_at: Option<DateTime<Utc>>, evidence: Value, next: &str| {
        out.push(Candidate { rule, entity, entity_id: h.id, occurrence, zone_id: h.zone_id, severity, due_at, evidence, next_action: next.into() });
    };

    let past: Vec<Hit> = rows(db, &hit_sql("res_planned_tasks r", &format!("r.scheduled_date < $1 AND {PLAN_UNRESOLVED}")), vec![today.into()]).await?;
    for h in &past {
        let date = h.date.unwrap_or(today);
        add(AlertRule::PastScheduledDate, "plan", h, date.to_string(), rule_severity(AlertRule::PastScheduledDate, false), Some(manila_midnight(date)), json!({ "scheduled_date": date }), "Review matches or set a new date with a reason.");
    }
    let plans: Vec<Hit> = rows(db, &hit_sql("res_planned_tasks r", &format!("r.scheduled_date = $1 AND {PLAN_UNRESOLVED}")), vec![today.into()]).await?;
    let orders: Vec<Hit> = rows(db, &hit_sql("res_work_orders r", "r.origin = 'native' AND r.scheduled_date = $1 AND r.lifecycle NOT IN ('Verified', 'Closed')"), vec![today.into()]).await?;
    for (entity, hits) in [("plan", &plans), ("order", &orders)] {
        for h in hits {
            add(AlertRule::DueToday, entity, h, today.to_string(), rule_severity(AlertRule::DueToday, false), Some(manila_midnight(today + chrono::Duration::days(1))), json!({ "scheduled_date": today }), "Do the work today, or move the date.");
        }
    }

    let aging: Vec<AgingHit> = rows(
        db,
        &format!(
            "SELECT jsonb_build_object('zone_id', z.id, 'warning', z.warning_threshold_days, 'overdue', z.overdue_threshold_days, 'last', max((o.observed_at AT TIME ZONE 'Asia/Manila')::date)) AS j \
             FROM res_zones z JOIN res_monitoring_definitions d ON d.zone_id = z.id JOIN res_monitoring_observations o ON o.definition_id = d.id \
             WHERE NOT z.historical AND {EVIDENCE} GROUP BY z.id"
        ),
        vec![],
    )
    .await?;
    for a in aging {
        let state = inspection_aging(a.last, today, a.warning, a.overdue);
        let overdue = state == Aging::Overdue;
        if !overdue && state != Aging::Warning {
            continue; // Unknown (no evidence) and Current raise nothing
        }
        let (days, last) = (if overdue { a.overdue.unwrap_or(AGING_OVERDUE_DEFAULT_DAYS) } else { a.warning.unwrap_or(AGING_WARNING_DEFAULT_DAYS) }, a.last.unwrap_or(today));
        let h = Hit { id: a.zone_id, zone_id: Some(a.zone_id), date: a.last };
        let key = if overdue { "overdue" } else { "warning" };
        add(
            AlertRule::InspectionAging,
            "zone",
            &h,
            key.into(),
            rule_severity(AlertRule::InspectionAging, overdue),
            Some(manila_midnight(last + chrono::Duration::days(days as i64))),
            json!({ "last_evidence": last, "days_since": (today - last).num_days(), "threshold_days": days, "state": key }),
            "Inspect the zone and log an observation.",
        );
    }

    let missed: Vec<Hit> = rows(db, &hit_sql("res_monitoring_definitions r", "r.active AND r.next_due < $1"), vec![today.into()]).await?;
    for h in &missed {
        let date = h.date.unwrap_or(today);
        add(AlertRule::MonitoringMissed, "definition", h, date.to_string(), rule_severity(AlertRule::MonitoringMissed, false), Some(manila_midnight(date)), json!({ "next_due": date }), "Do the check and log the result.");
    }

    let stale: Vec<Hit> = rows(
        db,
        &hit_sql("res_reminders r LEFT JOIN res_work_orders o ON o.id = r.work_order_id", "r.fire_at < $1 AND r.dismissed IS NOT TRUE AND r.suppressed_at IS NULL"),
        vec![now.into()],
    )
    .await?;
    for h in &stale {
        add(AlertRule::StaleReminder, "reminder", h, "stale".into(), rule_severity(AlertRule::StaleReminder, false), None, json!({ "fired_on": h.date }), "Check the access request, then suppress the reminder with a reason.");
    }

    let incomplete: Vec<Hit> = rows(
        db,
        &hit_sql(
            "res_work_orders r",
            &format!(
                "(r.import_status = 'historical_completed' OR r.lifecycle IN ('Submitted', 'Verified', 'Closed')) \
                 AND EXISTS (SELECT 1 FROM res_work_order_tasks t WHERE t.work_order_id = r.id AND NOT ({TASK_DONE}))"
            ),
        ),
        vec![],
    )
    .await?;
    for h in &incomplete {
        add(AlertRule::IncompleteChecklist, "order", h, "checklist".into(), rule_severity(AlertRule::IncompleteChecklist, false), None, json!({}), "Finish or explain the tasks that are not done.");
    }

    let critical: Vec<Hit> = rows(db, &hit_sql("res_findings r", "r.severity = 'Critical' AND r.status <> 'Verified'"), vec![]).await?;
    for h in &critical {
        add(AlertRule::Critical, "finding", h, "open".into(), rule_severity(AlertRule::Critical, false), None, json!({}), "Acknowledge now, then resolve the finding.");
    }

    // Phase 12A. Equipment that needs repair: the import says so and no open work is linked, or a finding is open.
    #[derive(Deserialize)]
    struct RepairHit {
        id: Uuid,
        zone_id: Option<Uuid>,
        needs_repair: bool,
        open_findings: i64,
    }
    let repair: Vec<RepairHit> = rows(
        db,
        &format!(
            "SELECT jsonb_build_object('id', r.id, 'zone_id', r.zone_id, 'needs_repair', {NEEDS_REPAIR}, \
             'open_findings', (SELECT count(*) FROM res_findings f WHERE f.equipment_id = r.id AND f.status = 'Open')) AS j \
             FROM res_equipment r WHERE r.retired_at IS NULL AND ({NEEDS_REPAIR} OR EXISTS (SELECT 1 FROM res_findings f WHERE f.equipment_id = r.id AND f.status = 'Open'))"
        ),
        vec![],
    )
    .await?;
    for r in repair {
        let h = Hit { id: r.id, zone_id: r.zone_id, date: None };
        add(AlertRule::AssetRepair, "equipment", &h, "repair".into(), rule_severity(AlertRule::AssetRepair, false), None, json!({ "needs_repair": r.needs_repair, "open_findings": r.open_findings }), "Assess and create linked work.");
    }

    // End of life: passed (High) or within the warning days (Routine). No date, no alert; retired equipment is done with.
    let eol: Vec<Hit> = rows(
        db,
        "SELECT jsonb_build_object('id', r.id, 'zone_id', r.zone_id, 'date', r.eol_date) AS j FROM res_equipment r \
         WHERE r.retired_at IS NULL AND lower(btrim(coalesce(r.status, ''))) <> 'retired' AND r.eol_date IS NOT NULL AND r.eol_date <= $1",
        vec![(today + chrono::Duration::days(EOL_WARNING_DAYS)).into()],
    )
    .await?;
    for h in &eol {
        let date = h.date.unwrap_or(today);
        let Some(state) = eol_state(Some(date), today, EOL_WARNING_DAYS) else { continue };
        let passed = state == EolState::Passed;
        add(
            AlertRule::Eol, "equipment", h, (if passed { "passed" } else { "soon" }).into(), rule_severity(AlertRule::Eol, passed), Some(manila_midnight(date)),
            json!({ "eol_date": date, "days_left": (date - today).num_days() }), "Request a replacement, or retire the equipment with a reason.",
        );
    }

    // A native order coming up without a current access permission. Never bypassed.
    let upcoming: Vec<Hit> = rows(
        db,
        &hit_sql("res_work_orders r", "r.origin = 'native' AND r.lifecycle IN ('Planned', 'Assigned') AND r.scheduled_date BETWEEN $1 AND $2"),
        vec![today.into(), (today + chrono::Duration::days(PERMISSION_LOOKAHEAD_DAYS)).into()],
    )
    .await?;
    for h in &upcoming {
        let date = h.date.unwrap_or(today);
        if !permission_window(date, today) || has_current_access(db, h.id, h.zone_id, now).await? {
            continue;
        }
        add(AlertRule::PermissionBlocked, "order", h, date.to_string(), rule_severity(AlertRule::PermissionBlocked, false), Some(manila_midnight(date)), json!({ "scheduled_date": date }), "Contact the authorized guard; never bypass.");
    }

    // Replacement requests that wait too long, and follow-ups past their due date. Native requests only: imported ones are history.
    let waiting: Vec<Hit> = rows(
        db,
        "SELECT jsonb_build_object('id', q.id, 'zone_id', COALESCE(q.zone_id, e.zone_id), 'date', ((CASE q.stage WHEN 'Submitted' THEN q.submitted_at ELSE q.responded_at END) AT TIME ZONE 'Asia/Manila')::date, 'stage', q.stage) AS j \
         FROM res_replacement_requests q LEFT JOIN res_equipment e ON e.id = q.device_id WHERE q.origin = 'native' AND q.stage IN ('Submitted', 'Approved')",
        vec![],
    )
    .await?;
    let stages: HashMap<Uuid, ReplacementStage> = rows::<Value>(db, "SELECT jsonb_build_object('id', id, 'stage', stage) AS j FROM res_replacement_requests WHERE origin = 'native' AND stage IN ('Submitted', 'Approved')", vec![])
        .await?
        .into_iter()
        .filter_map(|j| Some((j["id"].as_str()?.parse().ok()?, ReplacementStage::parse(j["stage"].as_str()?)?)))
        .collect();
    for h in &waiting {
        let (Some(since), Some(stage)) = (h.date, stages.get(&h.id).copied()) else { continue };
        if !replacement_stalled(stage, since, today) {
            continue;
        }
        let (key, limit) = if stage == ReplacementStage::Submitted { ("decision", REPLACEMENT_DECISION_DAYS) } else { ("progress", REPLACEMENT_PROGRESS_DAYS) };
        let mut next = stage.next_milestone().to_string();
        next.replace_range(..1, &next[..1].to_uppercase());
        add(
            AlertRule::Replacement, "replacement", h, key.into(), rule_severity(AlertRule::Replacement, false), Some(manila_midnight(since + chrono::Duration::days(limit))),
            json!({ "stage": stage.key(), "since": since, "days_waiting": (today - since).num_days() }), &format!("{next}."),
        );
    }
    let followups: Vec<Hit> = rows(
        db,
        "SELECT jsonb_build_object('id', f.id, 'zone_id', COALESCE(q.zone_id, e.zone_id), 'date', f.due_date) AS j FROM res_replacement_followups f \
         JOIN res_replacement_requests q ON q.id = f.request_id LEFT JOIN res_equipment e ON e.id = q.device_id \
         WHERE f.done_at IS NULL AND f.due_date < $1 AND q.stage IS DISTINCT FROM 'Cancelled'",
        vec![today.into()],
    )
    .await?;
    for h in &followups {
        let date = h.date.unwrap_or(today);
        if followup_overdue(Some(date), false, today) {
            add(AlertRule::Replacement, "followup", h, date.to_string(), rule_severity(AlertRule::Replacement, false), Some(manila_midnight(date)), json!({ "due_date": date }), "Do the follow-up and mark it done.");
        }
    }
    Ok(out)
}

/// Runs the sweep at `now`. Safe to run any number of times: a condition that already has an open alert adds nothing.
pub async fn sweep(db: &impl ConnectionTrait, now: DateTime<Utc>) -> AppResult<SweepSummary> {
    let existing: HashMap<(String, String, Uuid, String), (Uuid, AlertLifecycle)> = rows::<Value>(
        db,
        "SELECT jsonb_build_object('id', id, 'rule', rule, 'entity', entity, 'entity_id', entity_id, 'occurrence', occurrence, 'lifecycle', lifecycle) AS j FROM res_alerts",
        vec![],
    )
    .await?
    .into_iter()
    .filter_map(|j| {
        let key = (j["rule"].as_str()?.to_string(), j["entity"].as_str()?.to_string(), j["entity_id"].as_str()?.parse().ok()?, j["occurrence"].as_str()?.to_string());
        Some((key, (j["id"].as_str()?.parse().ok()?, AlertLifecycle::parse(j["lifecycle"].as_str()?)?)))
    })
    .collect();
    let mut summary = SweepSummary::default();
    for c in candidates(db, now).await? {
        let key = (c.rule.key().to_string(), c.entity.to_string(), c.entity_id, c.occurrence.clone());
        let found = existing.get(&key).copied();
        match sweep_action(found.map(|(_, l)| l)) {
            SweepAction::Keep => summary.kept += 1,
            SweepAction::Create => {
                let row = db
                    .query_one(st(
                        "INSERT INTO res_alerts (rule, entity, entity_id, occurrence, zone_id, severity, due_at, escalation_due_at, evidence, next_action, opened_at) \
                         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) ON CONFLICT (rule, entity, entity_id, occurrence) DO NOTHING RETURNING id",
                        vec![
                            c.rule.key().into(), c.entity.into(), c.entity_id.into(), c.occurrence.clone().into(), c.zone_id.into(), c.severity.key().into(), c.due_at.into(),
                            escalation_due(now, c.severity).into(), c.evidence.clone().into(), c.next_action.clone().into(), now.into(),
                        ],
                    ))
                    .await?;
                match row {
                    Some(r) => {
                        event(db, r.try_get("", "id")?, None, None, "Open").await?;
                        summary.created += 1;
                    }
                    None => summary.kept += 1, // another sweep created it first
                }
            }
            SweepAction::Reopen => {
                let (id, was) = found.expect("a reopen has an existing alert");
                let done = db
                    .execute(st(
                        "UPDATE res_alerts SET lifecycle = 'Open', reopened_count = reopened_count + 1, version = version + 1, opened_at = $2, escalation_due_at = $3, severity = $4, \
                         due_at = $5, evidence = $6, next_action = $7, acknowledged_by = NULL, acknowledged_at = NULL, assigned_by = NULL, assigned_at = NULL, \
                         resolved_by = NULL, resolved_at = NULL, resolution_sealed = NULL, verified_by = NULL, verified_at = NULL \
                         WHERE id = $1 AND lifecycle IN ('Resolved', 'Verified')",
                        vec![id.into(), now.into(), escalation_due(now, c.severity).into(), c.severity.key().into(), c.due_at.into(), c.evidence.clone().into(), c.next_action.clone().into()],
                    ))
                    .await?;
                if done.rows_affected() > 0 {
                    event(db, id, None, Some(was.key()), "Open").await?;
                    summary.reopened += 1;
                } else {
                    summary.kept += 1;
                }
            }
        }
    }
    Ok(summary)
}

/// One row of an alert's history (append-only). `note` is sealed by the caller when it holds personal text.
pub async fn event(db: &impl ConnectionTrait, alert: Uuid, actor: Option<Uuid>, from: Option<&str>, to: &str) -> AppResult<()> {
    event_with(db, alert, actor, from, to, None).await
}

pub async fn event_with(db: &impl ConnectionTrait, alert: Uuid, actor: Option<Uuid>, from: Option<&str>, to: &str, note_sealed: Option<Value>) -> AppResult<()> {
    db.execute(st(
        "INSERT INTO res_alert_events (alert_id, actor, from_state, to_state, note_sealed) VALUES ($1, $2, $3, $4, $5)",
        vec![alert.into(), actor.into(), from.map(str::to_string).into(), to.into(), note_sealed.into()],
    ))
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shared_predicates_use_the_aliases_their_callers_expect() {
        assert!(PLAN_UNRESOLVED.starts_with("NOT (") && PLAN_UNRESOLVED.contains("converted_at IS NULL") && PLAN_UNRESOLVED.contains("'Confirmed'"));
        assert!(EVIDENCE.contains("o.result_kind") && EVIDENCE.contains("d.range_min") && EVIDENCE.contains("passed IS TRUE"));
        assert!(TASK_DONE.contains("'done'") && ALERT_OPEN.contains("'Assigned'") && !ALERT_OPEN.contains("Resolved"));
    }

    #[test]
    fn each_rule_reads_its_own_zone_and_date() {
        let sql = hit_sql("res_reminders r LEFT JOIN res_work_orders o ON o.id = r.work_order_id", "x");
        assert!(sql.contains("'zone_id', o.zone_id") && sql.contains("fire_at AT TIME ZONE 'Asia/Manila'"), "{sql}");
        assert!(hit_sql("res_monitoring_definitions r", "x").contains("'date', r.next_due"));
        assert!(hit_sql("res_planned_tasks r", "x").contains("'date', r.scheduled_date"));
        assert!(hit_sql("res_findings r", "x").contains("'date', NULL::date"));
    }

    // ---- database tests (skip without SITEMONITOR_TEST_DATABASE_URL); each runs in a transaction that is rolled back ----

    async fn fixture(db: &sea_orm::DatabaseConnection) -> sea_orm::DatabaseTransaction {
        use sea_orm::TransactionTrait;
        use sha2::{Digest, Sha256};
        let txn = db.begin().await.unwrap();
        let all: Vec<&str> = crate::tables::ALL.iter().map(|(t, _)| *t).filter(|t| t.starts_with("res_") || *t == "fin_replacement_links").collect();
        crate::testdb::estate_lock(&txn).await;
        txn.execute_unprepared(&format!("TRUNCATE {}", all.join(", "))).await.unwrap();
        const FIXTURE: &str = include_str!("../../tests/fixtures/residential_synthetic.json");
        let sha = format!("{:x}", Sha256::digest(FIXTURE.as_bytes()));
        crate::services::residential_import::import_in(&txn, FIXTURE.as_bytes(), "synthetic.json", &crate::services::residential_import::Options { commit: true, approved_sha256: Some(sha) }).await.unwrap();
        ensure_catalog(&txn).await.unwrap();
        txn
    }

    async fn n(db: &impl ConnectionTrait, sql: &str) -> i64 {
        count(db, sql, vec![]).await.unwrap()
    }

    #[tokio::test]
    async fn a_sweep_twice_adds_nothing_and_a_resolved_alert_reopens_when_its_condition_returns() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let now = Utc::now();
        let first = sweep(&txn, now).await.unwrap();
        assert!(first.created > 0 && first.reopened == 0);
        let total = n(&txn, "SELECT count(*) AS n FROM res_alerts").await;
        let second = sweep(&txn, now).await.unwrap();
        assert_eq!((second.created, second.reopened), (0, 0), "idempotent");
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_alerts").await, total);
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_alert_events").await, total, "one 'Open' event per alert");
        // The fixture's imported checklists raise IncompleteChecklist; a person resolves one, the condition still holds, it reopens.
        let id: Uuid = txn.query_one(st("SELECT id FROM res_alerts WHERE rule = 'IncompleteChecklist' LIMIT 1", vec![])).await.unwrap().expect("t3 is not done under a completed order").try_get("", "id").unwrap();
        txn.execute(st("UPDATE res_alerts SET lifecycle = 'Resolved', resolved_at = now() WHERE id = $1", vec![id.into()])).await.unwrap();
        let third = sweep(&txn, now).await.unwrap();
        assert_eq!(third.reopened, 1);
        let row = txn.query_one(st("SELECT lifecycle, reopened_count FROM res_alerts WHERE id = $1", vec![id.into()])).await.unwrap().unwrap();
        assert_eq!((row.try_get::<String>("", "lifecycle").unwrap(), row.try_get::<i32>("", "reopened_count").unwrap()), ("Open".to_string(), 1));
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_alert_events WHERE from_state = 'Resolved' AND to_state = 'Open'").await, 1);
        // An acknowledged alert is kept as it is.
        txn.execute(st("UPDATE res_alerts SET lifecycle = 'Acknowledged' WHERE id = $1", vec![id.into()])).await.unwrap();
        assert_eq!(sweep(&txn, now).await.unwrap().reopened, 0);
        // Rows can't be rewritten in the history.
        assert!(txn.execute_unprepared("DELETE FROM res_alert_events").await.is_err());
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn no_evidence_raises_no_aging_alert_and_a_zone_threshold_beats_the_defaults() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let now = Utc::now();
        sweep(&txn, now).await.unwrap();
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_alerts WHERE rule = 'InspectionAging'").await, 0, "no observations: Unknown, not overdue");
        let zone: Uuid = txn.query_one(st("SELECT id FROM res_zones WHERE source_id = 'z1'", vec![])).await.unwrap().unwrap().try_get("", "id").unwrap();
        let def: Uuid = txn
            .query_one(st("INSERT INTO res_monitoring_definitions (zone_id, check_key, frequency_days, next_due) VALUES ($1, 'leaks', 7, $2) RETURNING id", vec![zone.into(), (manila_today(now) + chrono::Duration::days(30)).into()]))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "id")
            .unwrap();
        // z1 has its own thresholds (warning 14, overdue 30). 15 days ago: warning under the zone's value, current under the default 21.
        txn.execute(st("INSERT INTO res_monitoring_observations (definition_id, observed_at, result_kind) VALUES ($1, $2, 'Observation')", vec![def.into(), (now - chrono::Duration::days(15)).into()])).await.unwrap();
        sweep(&txn, now).await.unwrap();
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_alerts WHERE rule = 'InspectionAging' AND occurrence = 'warning'").await, 1);
        // A check that could not be done is not evidence.
        txn.execute(st("UPDATE res_monitoring_observations SET observed_at = $2 WHERE definition_id = $1", vec![def.into(), (now - chrono::Duration::days(1)).into()])).await.unwrap();
        txn.execute(st("UPDATE res_monitoring_observations SET result_kind = 'NotAccessible', reason = 'Locked' WHERE definition_id = $1", vec![def.into()])).await.unwrap();
        let cands = candidates(&txn, now).await.unwrap();
        assert!(!cands.iter().any(|c| c.rule == AlertRule::InspectionAging), "not accessible is not coverage, so there is no evidence at all");
        txn.rollback().await.unwrap();
    }

    #[test]
    fn the_new_rules_have_their_own_zone_date_and_severity() {
        assert_eq!(rule_severity(AlertRule::Eol, true), AlertSeverity::High);
        assert_eq!(rule_severity(AlertRule::Eol, false), AlertSeverity::Routine);
        assert!([AlertRule::AssetRepair, AlertRule::PermissionBlocked, AlertRule::Replacement].iter().all(|r| rule_severity(*r, false) == AlertSeverity::Routine));
        assert!(NEEDS_REPAIR.contains("needs repair") && NEEDS_REPAIR.contains("res_asset_events") && NEEDS_REPAIR.contains("historical_open"));
        // The dates are Manila dates: 16:00 UTC is already the next day, so the 7th day is not yet "more than 7".
        use shared::residential_assets::{replacement_stalled, ReplacementStage::Submitted};
        let at = |s: &str| s.parse::<DateTime<Utc>>().unwrap();
        let since = manila_today(at("2026-12-23T16:00:00Z"));
        assert_eq!(since.to_string(), "2026-12-24");
        assert!(!replacement_stalled(Submitted, since, manila_today(at("2026-12-31T15:59:59Z"))), "still 12-31 in Manila: 7 days");
        assert!(replacement_stalled(Submitted, since, manila_today(at("2026-12-31T16:00:00Z"))), "midnight Manila: 8 days");
    }

    #[tokio::test]
    async fn the_new_rules_raise_once_dedupe_and_reopen_when_the_condition_returns() {
        use crate::routes::maint::residential_access::{create_in as request_access, respond_in, revoke_in};
        use crate::routes::maint::residential_assets::testkit::{accounts, native_order, office, spec};
        use crate::routes::maint::residential_assets::{event_in, insert_native};
        use crate::routes::maint::residential_replace as rep;
        use shared::residential_assets::*;
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let (a, b) = accounts(&txn).await;
        let scope = office();
        let now: DateTime<Utc> = "2026-12-07T04:00:00Z".parse().unwrap();
        let today = manila_today(now);
        let day = |d: i64| today + chrono::Duration::days(d);
        let z1: Uuid = txn.query_one(st("SELECT id FROM res_zones WHERE source_id = 'z1'", vec![])).await.unwrap().unwrap().try_get("", "id").unwrap();
        let equip = |label: &'static str, status: &'static str, eol: Option<NaiveDate>| {
            let txn = &txn;
            async move { insert_native(txn, a, z1, None, &EquipmentSpec { status: status.into(), eol_date: eol, ..spec(label) }, now).await.unwrap() }
        };
        // End of life: yesterday (High), today and exactly 30 days ahead (Routine), 31 days ahead (nothing), no date (nothing).
        let (e_passed, e_today, e_30, e_31, e_none) = (equip("E passed", "ok", Some(day(-1))).await, equip("E today", "ok", Some(day(0))).await, equip("E 30", "ok", Some(day(30))).await, equip("E 31", "ok", Some(day(31))).await, equip("E none", "ok", None).await);
        // Needs repair: no work, linked open work, and an open finding on equipment that is fine.
        let (r_alone, r_linked, r_finding) = (equip("R alone", "needs repair", None).await, equip("R linked", "Needs Repair", None).await, equip("R finding", "ok", None).await);
        let open_order = native_order(&txn, a, z1, None).await;
        event_in(&txn, a, &scope, r_linked, &EventNew { action: "inspected".into(), custom_action: String::new(), note: String::new(), work_order_id: Some(open_order) }, now).await.unwrap();
        txn.execute(st("INSERT INTO res_findings (zone_id, equipment_id, severity, status, description_sealed) VALUES ($1, $2, 'Routine', 'Open', to_jsonb('x'::text))", vec![z1.into(), r_finding.into()])).await.unwrap();
        // Permission: 3 days ahead without one, 4 days ahead, covered, and only a pending answer.
        let planned = |date: NaiveDate| {
            let txn = &txn;
            async move {
                let id = native_order(txn, a, z1, Some(date)).await;
                txn.execute(st("UPDATE res_work_orders SET lifecycle = 'Planned' WHERE id = $1", vec![id.into()])).await.unwrap();
                id
            }
        };
        let (o3, o4, o_covered, o_pending) = (planned(day(3)).await, planned(day(4)).await, planned(day(1)).await, planned(day(2)).await);
        let ask = |order: Uuid| {
            let (txn, scope) = (&txn, &scope);
            async move { request_access(txn, a, scope, &AccessNew { scope: AccessScope::WorkOrder, work_order_id: Some(order), zone_id: None, guard_id: None, window_start: None, window_end: None, expires_at: None, notes: String::new() }, now).await.unwrap() }
        };
        let guard: Uuid = txn.query_one(st("INSERT INTO res_people (kind, source_key, name_sealed, active) VALUES ('Guard', 'g-alerts', to_jsonb('G'::text), true) RETURNING id", vec![])).await.unwrap().unwrap().try_get("", "id").unwrap();
        let answer = |req: Uuid, version: i32| {
            let (txn, scope) = (&txn, &scope);
            async move { respond_in(txn, a, scope, req, &AccessRespond { decision: AccessDecision::Approved, guard_id: Some(guard), responded_at: now, notes: String::new(), version }, now).await.unwrap() }
        };
        let covered = ask(o_covered).await;
        answer(covered, 1).await;
        ask(o_pending).await;
        // Replacements: 7 and 8 days undecided; approved 14 and 15 days ago; a forwarded old one; follow-ups due yesterday, today and done.
        let ago = |d: i64| now - chrono::Duration::days(d);
        let request = |label: &'static str, submitted: DateTime<Utc>| {
            let txn = &txn;
            let scope = &scope;
            async move {
                let dev = equip(label, "ok", None).await;
                rep::create_in(txn, a, scope, &ReplacementNew { device_id: dev, scope: ReplacementScope::Whole, part_name: None, reason: "Synthetic".into() }, submitted).await.unwrap()
            }
        };
        let (q7, q8, q14, q15, qf) = (request("Q7", ago(7)).await, request("Q8", ago(8)).await, request("Q14", ago(30)).await, request("Q15", ago(30)).await, request("QF", ago(40)).await);
        let approve = |q: Uuid, at: DateTime<Utc>| {
            let (txn, scope) = (&txn, &scope);
            async move { rep::decide_in(txn, b, scope, q, &ReplacementDecide { approve: true, notes: String::new(), version: 1 }, at).await.unwrap() }
        };
        approve(q14, ago(14)).await;
        approve(q15, ago(15)).await;
        approve(qf, ago(39)).await;
        rep::forward_in(&txn, a, &scope, qf, &StepRequest { version: 2 }, ago(30)).await.unwrap();
        let f_late = rep::followup_in(&txn, a, &scope, q7, &FollowupNew { responsible_user_id: None, due_date: Some(day(-1)), note: "Late".into() }, now).await.unwrap();
        rep::followup_in(&txn, a, &scope, q7, &FollowupNew { responsible_user_id: None, due_date: Some(day(0)), note: "Due today".into() }, now).await.unwrap();
        let f_done = rep::followup_in(&txn, a, &scope, q7, &FollowupNew { responsible_user_id: None, due_date: Some(day(-5)), note: "Done".into() }, now).await.unwrap();
        rep::followup_done_in(&txn, a, &scope, f_done.id, &StepRequest { version: 1 }, now).await.unwrap();

        let first = sweep(&txn, now).await.unwrap();
        assert!(first.created > 0);
        let alert = |rule: &'static str, entity: Uuid| {
            let txn = &txn;
            async move {
                txn.query_all(st("SELECT occurrence, severity FROM res_alerts WHERE rule = $1 AND entity_id = $2 ORDER BY occurrence", vec![rule.into(), entity.into()]))
                    .await
                    .unwrap()
                    .iter()
                    .map(|r| (r.try_get::<String>("", "occurrence").unwrap(), r.try_get::<String>("", "severity").unwrap()))
                    .collect::<Vec<_>>()
            }
        };
        let one = |o: &str, s: &str| vec![(o.to_string(), s.to_string())];
        assert_eq!(alert("Eol", e_passed).await, one("passed", "High"));
        assert_eq!(alert("Eol", e_today).await, one("soon", "Routine"));
        assert_eq!(alert("Eol", e_30).await, one("soon", "Routine"), "exactly 30 days ahead");
        assert!(alert("Eol", e_31).await.is_empty() && alert("Eol", e_none).await.is_empty(), "31 days ahead and no date are not alerts");
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_alerts a JOIN res_equipment e ON e.id = a.entity_id WHERE a.rule = 'Eol' AND e.source_id = '3'").await, 0, "equipment the import calls retired is done with");
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_alerts a JOIN res_equipment e ON e.id = a.entity_id WHERE a.rule = 'Eol' AND e.source_id = 'e2'").await, 1, "the imported batch whose end of life passed");
        assert_eq!(alert("AssetRepair", r_alone).await, one("repair", "Routine"));
        assert_eq!(alert("AssetRepair", r_finding).await, one("repair", "Routine"), "an open finding");
        assert!(alert("AssetRepair", r_linked).await.is_empty(), "open work is linked");
        assert_eq!(alert("PermissionBlocked", o3).await, one(&day(3).to_string(), "Routine"), "exactly 3 days ahead, no permission");
        assert_eq!(alert("PermissionBlocked", o_pending).await, one(&day(2).to_string(), "Routine"), "a pending answer is no permission");
        assert!(alert("PermissionBlocked", o4).await.is_empty() && alert("PermissionBlocked", o_covered).await.is_empty(), "4 days ahead, and a current approval");
        assert_eq!(alert("Replacement", q8).await, one("decision", "Routine"), "8 days undecided");
        assert!(alert("Replacement", q7).await.is_empty(), "exactly 7 days is not more than 7");
        assert_eq!(alert("Replacement", q15).await, one("progress", "Routine"), "approved 15 days ago, not forwarded");
        assert!(alert("Replacement", q14).await.is_empty() && alert("Replacement", qf).await.is_empty(), "14 days, and forwarded");
        assert_eq!(alert("Replacement", f_late.id).await, one(&day(-1).to_string(), "Routine"), "a follow-up past its date");
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_alerts WHERE rule = 'Replacement' AND entity = 'followup'").await, 1, "due today and done raise nothing");
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_alerts WHERE rule = 'Replacement' AND entity = 'replacement' AND occurrence = 'decision' AND next_action = 'Decide the request.'").await, 1);
        // No duplicates on a second sweep.
        let total = n(&txn, "SELECT count(*) AS n FROM res_alerts").await;
        let second = sweep(&txn, now).await.unwrap();
        assert_eq!((second.created, second.reopened), (0, 0));
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_alerts").await, total);
        // Reopen: the permission arrives, the alert is resolved by a person and stays resolved; revoking it brings the condition back.
        let granted = ask(o3).await;
        answer(granted, 1).await;
        txn.execute(st("UPDATE res_alerts SET lifecycle = 'Resolved', resolved_at = now() WHERE rule = 'PermissionBlocked' AND entity_id = $1", vec![o3.into()])).await.unwrap();
        assert_eq!(sweep(&txn, now).await.unwrap().reopened, 0, "the condition is gone");
        revoke_in(&txn, b, &scope, granted, &AccessRevoke { version: 2, reason: "Gate closed".into() }, now).await.unwrap();
        assert_eq!(sweep(&txn, now).await.unwrap().reopened, 1, "the condition is back");
        assert_eq!(n(&txn, &format!("SELECT count(*) AS n FROM res_alerts WHERE rule = 'PermissionBlocked' AND entity_id = '{o3}' AND lifecycle = 'Open' AND reopened_count = 1")).await, 1);
        txn.rollback().await.unwrap();
    }
}
