//! Database tests for the schedule and controls (Phase 30 / B5). They skip without
//! `SITEMONITOR_TEST_DATABASE_URL`, work in a transaction they roll back, and take the estate lock. The
//! route rules (who may decide, versions) are covered end to end in `e2e/tests/76-construction-schedule.spec.ts`.

use sea_orm::{DatabaseTransaction, Statement, TransactionTrait};
use serde_json::json;
use shared::UserRole;

use super::*;
use crate::services::construction::sync_project;

async fn setup() -> Option<(DatabaseTransaction, Uuid)> {
    let db = crate::testdb::connect().await?;
    let txn = db.begin().await.unwrap();
    crate::testdb::estate_lock(&txn).await;
    let (map, area) = (Uuid::new_v4(), Uuid::new_v4());
    txn.execute_unprepared(&format!(
        "INSERT INTO base_map_versions (id, version_name, orthographic_image_url) VALUES ('{map}', 'Schedule test', '');
         INSERT INTO spatial_areas (id, base_map_id, name, zone_class) VALUES ('{area}', '{map}', 'Schedule test zone', 'Recreational');"
    ))
    .await
    .unwrap();
    Some((txn, area))
}

/// An in-progress project with one phase; returns (project, phase).
async fn project(txn: &DatabaseTransaction, area: Uuid) -> (Uuid, Uuid) {
    let id = Uuid::new_v4();
    txn.execute(st(
        "INSERT INTO work_items (id, area_id, stream, title, description, status, calculated_progress, original_deadline, current_target_deadline,
                                 group_leader_name, group_leader_phone, site_qc_officer_name, site_qc_officer_phone, admin_coordinator_name, admin_coordinator_phone, domain)
         VALUES ($1, $2, 'CapitalProject', 'Schedule test', '', 'InProgress', 0, now(), now(), '', '', '', '', '', '', 'Construction')",
        vec![id.into(), area.into()],
    ))
    .await
    .unwrap();
    let phase = Uuid::new_v4();
    txn.execute(st(
        "INSERT INTO project_phases (id, work_item_id, phase_name, order_index, weight_percentage, is_completed) VALUES ($1, $2, 'Works', 1, 100, false)",
        vec![phase.into(), id.into()],
    ))
    .await
    .unwrap();
    sync_project(txn, id).await.unwrap();
    (id, phase)
}

/// A planned activity with a duration (working days) and an optional earliest start.
async fn activity(txn: &DatabaseTransaction, id: Uuid, phase: Uuid, code: &str, duration: Option<i32>, start: Option<NaiveDate>) -> Uuid {
    txn.query_one(st(
        "INSERT INTO cp_activities (work_item_id, phase_id, source, code, name, unit, method, planned_qty_e4, weight_e4, order_index, duration_days, planned_start)
         VALUES ($1, $2, 'Plan', $3, 'Work', 'm', 'Quantity', 100000, 10000, 1, $4, $5) RETURNING id",
        vec![id.into(), phase.into(), code.into(), duration.into(), start.into()],
    ))
    .await
    .unwrap()
    .unwrap()
    .try_get("", "id")
    .unwrap()
}

async fn user(txn: &DatabaseTransaction, area: Uuid) -> Uuid {
    let id = Uuid::new_v4();
    txn.execute(st(
        "INSERT INTO users (id, name, role, phone, username, is_active, assigned_area_ids) VALUES ($1, 'Schedule test', $2, '', $3, true, $4)",
        vec![id.into(), crate::convert::enc(&UserRole::SiteMonitor).into(), format!("cp-sched-{id}").into(), json!([area]).into()],
    ))
    .await
    .unwrap();
    id
}

async fn refused(txn: &DatabaseTransaction, s: Statement) -> bool {
    let sp = txn.begin().await.unwrap();
    let failed = sp.execute(s).await.is_err();
    sp.rollback().await.unwrap();
    failed
}

async fn item(txn: &DatabaseTransaction, id: Uuid) -> work_item::Model {
    WorkItems::find_by_id(id).one(txn).await.unwrap().unwrap()
}

async fn live(txn: &DatabaseTransaction, id: Uuid) -> Vec<(String, String, String)> {
    txn.query_all(st("SELECT rule, severity, state FROM cp_alerts WHERE work_item_id = $1 ORDER BY raised_at", vec![id.into()]))
        .await
        .unwrap()
        .iter()
        .map(|r| (r.try_get::<String>("", "rule").unwrap(), r.try_get::<String>("", "severity").unwrap(), r.try_get::<String>("", "state").unwrap()))
        .collect()
}

async fn first_plan(txn: &DatabaseTransaction, id: Uuid) -> shared::materials::Plan {
    crate::services::inventory::requirements(txn, &[id]).await.unwrap().pop().unwrap().plans.pop().unwrap()
}

fn monday_after(d: NaiveDate) -> NaiveDate {
    use chrono::Datelike;
    d + Duration::days(7 - d.weekday().num_days_from_monday() as i64)
}

#[tokio::test]
async fn an_undated_project_shows_an_empty_schedule_and_raises_nothing() {
    let Some((txn, area)) = setup().await else { return };
    let (id, _) = project(&txn, area).await;
    let s = load(&txn, &item(&txn, id).await, Utc::now()).await.unwrap();
    assert_eq!(s.activities.len(), 1, "the phase milestone is listed");
    assert!(s.activities[0].dates.is_none() && s.start.is_none() && s.problem.is_none());
    assert!(s.baseline.is_none() && s.planned_percent.is_none());
    assert!(!s.calendar.saved && s.calendar.weekdays == MON_TO_SAT);
    sweep(&txn, Utc::now()).await.unwrap();
    let alerts: i64 = txn.query_one(st("SELECT count(*)::bigint AS n FROM cp_alerts WHERE work_item_id = $1", vec![id.into()])).await.unwrap().unwrap().try_get("", "n").unwrap();
    assert_eq!(alerts, 0);
    sign_off_gate(&txn, id).await.unwrap();
    txn.rollback().await.unwrap();
}

#[tokio::test]
async fn the_critical_path_follows_links_and_the_calendar_and_baselines_are_append_only() {
    let Some((txn, area)) = setup().await else { return };
    let (id, phase) = project(&txn, area).await;
    let me = user(&txn, area).await;
    let mon = monday_after(crate::services::construction_daily::today(Utc::now()) + Duration::days(7));
    let a = activity(&txn, id, phase, "A", Some(3), Some(mon)).await;
    let b = activity(&txn, id, phase, "B", Some(2), None).await;
    let c = activity(&txn, id, phase, "C", Some(1), None).await;
    for (p, s) in [(a, b), (a, c)] {
        txn.execute(st("INSERT INTO cp_dependencies (work_item_id, pred_id, succ_id) VALUES ($1, $2, $3)", vec![id.into(), p.into(), s.into()])).await.unwrap();
    }
    let s = load(&txn, &item(&txn, id).await, Utc::now()).await.unwrap();
    let by = |x: Uuid| s.activities.iter().find(|r| r.id == x).unwrap().dates.clone().unwrap();
    assert_eq!(by(a).early_finish, mon + Duration::days(2));
    assert_eq!(by(b).early_start, mon + Duration::days(3), "B waits for A");
    assert!(by(b).critical && !by(c).critical);
    assert_eq!(by(c).float_days, 1);
    assert_eq!(s.finish, Some(mon + Duration::days(4)));
    assert_eq!(s.next_three, vec![a], "only A has no unfinished predecessor");
    // A loop is caught before it's written; a link to another project's activity can't exist.
    assert!(would_loop(&txn, id, b, a).await.unwrap());
    let (other, other_phase) = project(&txn, area).await;
    let x = activity(&txn, other, other_phase, "X", Some(1), None).await;
    assert!(refused(&txn, st("INSERT INTO cp_dependencies (work_item_id, pred_id, succ_id) VALUES ($1, $2, $3)", vec![id.into(), a.into(), x.into()])).await);
    // A Monday-to-Friday calendar with Thursday off pushes B (and the finish) out.
    txn.execute(st("INSERT INTO cp_calendars (work_item_id, weekdays) VALUES ($1, 31)", vec![id.into()])).await.unwrap();
    txn.execute(st("INSERT INTO cp_holidays (work_item_id, day, name) VALUES ($1, $2, 'Test holiday')", vec![id.into(), (mon + Duration::days(3)).into()])).await.unwrap();
    let s2 = load(&txn, &item(&txn, id).await, Utc::now()).await.unwrap();
    assert_eq!(s2.activities.iter().find(|r| r.id == b).unwrap().dates.as_ref().unwrap().early_start, mon + Duration::days(4));
    // Baseline: one Original; then the plan slips and the variance shows; baselines can't be edited.
    capture_baseline(&txn, &item(&txn, id).await, me, None, mon).await.unwrap();
    assert!(refused(&txn, st("INSERT INTO cp_baselines (work_item_id, kind, finish, entries, captured_by) VALUES ($1, 'Original', now(), '[]', $2)", vec![id.into(), me.into()])).await);
    assert!(refused(&txn, st("UPDATE cp_baselines SET finish = finish + 1 WHERE work_item_id = $1", vec![id.into()])).await);
    txn.execute(st("UPDATE cp_activities SET duration_days = 5 WHERE id = $1", vec![a.into()])).await.unwrap();
    let s3 = load(&txn, &item(&txn, id).await, Utc::now()).await.unwrap();
    assert_eq!(s3.activities.iter().find(|r| r.id == b).unwrap().variance_days, Some(2));
    assert!(s3.planned_percent.is_some());
    txn.rollback().await.unwrap();
}

#[tokio::test]
async fn someone_else_decides_verifies_and_approves() {
    let Some((txn, area)) = setup().await else { return };
    let (id, _) = project(&txn, area).await;
    let (me, other) = (user(&txn, area).await, user(&txn, area).await);
    assert!(refused(&txn, st("INSERT INTO cp_variations (work_item_id, title, reason, requested_by, state, decided_by) VALUES ($1, 't', 'r', $2, 'Approved', $2)", vec![id.into(), me.into()])).await);
    assert!(refused(&txn, st("INSERT INTO cp_inspections (work_item_id, title, requested_by, state, decided_by, note) VALUES ($1, 't', $2, 'Failed', $2, 'n')", vec![id.into(), me.into()])).await);
    assert!(refused(&txn, st("INSERT INTO cp_inspections (work_item_id, title, requested_by, state, decided_by) VALUES ($1, 't', $2, 'Failed', $3)", vec![id.into(), me.into(), other.into()])).await, "a failure needs a note");
    assert!(refused(&txn, st("INSERT INTO cp_deficiencies (work_item_id, description, raised_by, state, fixed_by, verified_by) VALUES ($1, 'd', $2, 'Verified', $2, $2)", vec![id.into(), me.into()])).await);
    assert!(!refused(&txn, st("INSERT INTO cp_deficiencies (work_item_id, description, raised_by, state, fixed_by, verified_by) VALUES ($1, 'd', $2, 'Verified', $2, $3)", vec![id.into(), me.into(), other.into()])).await);
    assert!(refused(&txn, st("INSERT INTO cp_calendars (work_item_id, weekdays) VALUES ($1, 0)", vec![id.into()])).await, "a calendar needs a working day");
    txn.rollback().await.unwrap();
}

#[tokio::test]
async fn sign_off_waits_for_deficiencies_failed_inspections_and_critical_alerts() {
    let Some((txn, area)) = setup().await else { return };
    let (id, _) = project(&txn, area).await;
    let (me, other) = (user(&txn, area).await, user(&txn, area).await);
    sign_off_gate(&txn, id).await.unwrap();
    txn.execute(st("INSERT INTO cp_inspections (work_item_id, title, requested_by, state, decided_by, decided_at, note) VALUES ($1, 'Slab', $2, 'Failed', $3, now() - interval '1 hour', 'cracks')", vec![id.into(), me.into(), other.into()])).await.unwrap();
    assert!(sign_off_gate(&txn, id).await.unwrap_err().to_string().contains("failed inspection"));
    txn.execute(st("INSERT INTO cp_inspections (work_item_id, title, requested_by, state, decided_by, decided_at) VALUES ($1, 'Slab again', $2, 'Passed', $3, now())", vec![id.into(), me.into(), other.into()])).await.unwrap();
    sign_off_gate(&txn, id).await.unwrap();
    txn.execute(st("INSERT INTO cp_deficiencies (work_item_id, description, raised_by) VALUES ($1, 'Gap', $2)", vec![id.into(), me.into()])).await.unwrap();
    assert!(sign_off_gate(&txn, id).await.is_err());
    txn.execute(st("UPDATE cp_deficiencies SET state = 'Verified', fixed_by = $2, verified_by = $3 WHERE work_item_id = $1", vec![id.into(), me.into(), other.into()])).await.unwrap();
    sign_off_gate(&txn, id).await.unwrap();
    txn.execute(st("INSERT INTO cp_alerts (work_item_id, rule, dedupe_key, severity, message, due_on) VALUES ($1, 'LateStart', $2, 'Critical', 'm', now())", vec![id.into(), format!("test:{id}").into()])).await.unwrap();
    assert!(sign_off_gate(&txn, id).await.unwrap_err().to_string().contains("critical alert"));
    txn.rollback().await.unwrap();
}

#[tokio::test]
async fn the_sweep_raises_once_escalates_and_resolves() {
    let Some((txn, area)) = setup().await else { return };
    let (id, phase) = project(&txn, area).await;
    let me = user(&txn, area).await;
    let now = Utc::now();
    let today = crate::services::construction_daily::today(now);
    // Planned to start a week ago, nothing recorded: a late start (critical: it's the only activity).
    let a = activity(&txn, id, phase, "A", Some(3), Some(today - Duration::days(7))).await;
    assert!(sweep(&txn, now).await.unwrap());
    assert_eq!(live(&txn, id).await, vec![("LateStart".into(), "Critical".into(), "Open".into())]);
    assert!(!sweep(&txn, now).await.unwrap(), "a second run changes nothing");
    assert_eq!(live(&txn, id).await.len(), 1);
    // Moved to start in the future: the condition clears and the alert resolves itself.
    txn.execute(st("UPDATE cp_activities SET planned_start = $2 WHERE id = $1", vec![a.into(), (today + Duration::days(7)).into()])).await.unwrap();
    assert!(sweep(&txn, now).await.unwrap());
    assert_eq!(live(&txn, id).await[0].2, "Resolved");
    // An old open deficiency: a warning, escalated to critical once its due day passed unacknowledged.
    txn.execute(st("INSERT INTO cp_deficiencies (work_item_id, description, raised_by, raised_at) VALUES ($1, 'Old gap', $2, now() - interval '10 days')", vec![id.into(), me.into()])).await.unwrap();
    sweep(&txn, now).await.unwrap();
    assert_eq!(live(&txn, id).await[1], ("OpenDeficiency".into(), "Warning".into(), "Open".into()));
    sweep(&txn, now + Duration::days(4)).await.unwrap();
    assert_eq!(live(&txn, id).await[1].1, "Critical");
    // Resolved by hand: never raised again for the same key.
    txn.execute(st("UPDATE cp_alerts SET state = 'Resolved', resolved_by = $2, resolved_at = now(), note = 'accepted risk' WHERE work_item_id = $1 AND rule = 'OpenDeficiency'", vec![id.into(), me.into()])).await.unwrap();
    sweep(&txn, now).await.unwrap();
    assert_eq!(live(&txn, id).await.len(), 2);
    txn.rollback().await.unwrap();
}

#[tokio::test]
async fn materials_order_by_counts_working_days_once_a_calendar_is_saved() {
    let Some((txn, area)) = setup().await else { return };
    let (id, _) = project(&txn, area).await;
    let me = user(&txn, area).await;
    let item_id: Uuid = txn
        .query_one(st("INSERT INTO inv_items (code, name, unit) VALUES ($1, 'Cement', 'bag') RETURNING id", vec![format!("SCH-{}", &id.simple().to_string()[..8]).to_uppercase().into()]))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "id")
        .unwrap();
    // Required on a Monday, 2 working days of lead time.
    let need = monday_after(crate::services::construction_daily::today(Utc::now()) + Duration::days(30));
    let req: Uuid = txn
        .query_one(st("INSERT INTO cp_material_requirements (work_item_id, item_id, qty_e4, required_on) VALUES ($1, $2, 10000, $3) RETURNING id", vec![id.into(), item_id.into(), need.into()]))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "id")
        .unwrap();
    txn.execute(st(
        "INSERT INTO cp_procurement_plans (work_item_id, requirement_id, item_id, qty_e4, lead_time_days, requested_by) VALUES ($1, $2, $3, 10000, 2, $4)",
        vec![id.into(), req.into(), item_id.into(), me.into()],
    ))
    .await
    .unwrap();
    let p = first_plan(&txn, id).await;
    assert!(p.conditional);
    assert_eq!(p.order_by, need - Duration::days(2), "calendar days without a calendar");
    // Monday to Friday: two working days before Monday is Thursday.
    txn.execute(st("INSERT INTO cp_calendars (work_item_id, weekdays) VALUES ($1, 31)", vec![id.into()])).await.unwrap();
    let p = first_plan(&txn, id).await;
    assert!(!p.conditional);
    assert_eq!(p.order_by, need - Duration::days(4));
    txn.rollback().await.unwrap();
}
