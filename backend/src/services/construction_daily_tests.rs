//! Database tests for daily reporting (Phase 28 / B3). They skip without `SITEMONITOR_TEST_DATABASE_URL`,
//! work in a transaction they roll back, and take the estate lock. The route rules (the 15-minute
//! correction window, who may verify) are covered end to end in `e2e/tests/74-construction-daily.spec.ts`.

use sea_orm::{DatabaseTransaction, Statement, TransactionTrait};
use serde_json::json;
use shared::UserRole;

use super::*;
use crate::services::construction::{recalc, sync_project};

async fn setup() -> Option<(DatabaseTransaction, Uuid)> {
    let db = crate::testdb::connect().await?;
    let txn = db.begin().await.unwrap();
    crate::testdb::estate_lock(&txn).await;
    let (map, area) = (Uuid::new_v4(), Uuid::new_v4());
    txn.execute_unprepared(&format!(
        "INSERT INTO base_map_versions (id, version_name, orthographic_image_url) VALUES ('{map}', 'Daily test', '');
         INSERT INTO spatial_areas (id, base_map_id, name, zone_class) VALUES ('{area}', '{map}', 'Daily test zone', 'Recreational');"
    ))
    .await
    .unwrap();
    Some((txn, area))
}

/// An in-progress construction project with `phases` (name, weight) and their milestones.
async fn project(txn: &DatabaseTransaction, area: Uuid, phases: &[(&str, i32)]) -> (Uuid, Vec<Uuid>) {
    let id = Uuid::new_v4();
    txn.execute(st(
        "INSERT INTO work_items (id, area_id, stream, title, description, status, calculated_progress, original_deadline, current_target_deadline,
                                 group_leader_name, group_leader_phone, site_qc_officer_name, site_qc_officer_phone, admin_coordinator_name, admin_coordinator_phone, domain)
         VALUES ($1, $2, 'CapitalProject', 'Daily test', '', 'InProgress', 0, now(), now(), '', '', '', '', '', '', 'Construction')",
        vec![id.into(), area.into()],
    ))
    .await
    .unwrap();
    let mut ids = vec![];
    for (i, (name, weight)) in phases.iter().enumerate() {
        let pid = Uuid::new_v4();
        txn.execute(st(
            "INSERT INTO project_phases (id, work_item_id, phase_name, order_index, weight_percentage, is_completed) VALUES ($1, $2, $3, $4, $5, false)",
            vec![pid.into(), id.into(), (*name).into(), (i as i32 + 1).into(), (*weight).into()],
        ))
        .await
        .unwrap();
        ids.push(pid);
    }
    sync_project(txn, id).await.unwrap();
    (id, ids)
}

/// A planned activity of `phase`: 10 units, the whole phase's weight.
async fn planned(txn: &DatabaseTransaction, id: Uuid, phase: Uuid, code: &str) -> Uuid {
    txn.query_one(st(
        "INSERT INTO cp_activities (work_item_id, phase_id, source, code, name, unit, method, planned_qty_e4, weight_e4, order_index)
         VALUES ($1, $2, 'Plan', $3, 'Work', 'm', 'Quantity', 100000, 10000, 1) RETURNING id",
        vec![id.into(), phase.into(), code.into()],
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
        "INSERT INTO users (id, name, role, phone, username, is_active, assigned_area_ids) VALUES ($1, 'Daily test', $2, '', $3, true, $4)",
        vec![id.into(), crate::convert::enc(&UserRole::SiteMonitor).into(), format!("cp-daily-{id}").into(), json!([area]).into()],
    ))
    .await
    .unwrap();
    id
}

async fn n(txn: &DatabaseTransaction, sql: &str, values: Vec<sea_orm::Value>) -> i64 {
    txn.query_one(st(sql, values)).await.unwrap().unwrap().try_get::<i64>("", "n").unwrap()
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

fn at(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

#[tokio::test]
async fn the_sweep_marks_late_once_and_publishes_each_day_once() {
    let Some((txn, area)) = setup().await else { return };
    let (id, phases) = project(&txn, area, &[("Structure", 100)]).await;
    planned(&txn, id, phases[0], "S1").await;
    let counted_by_phases = (project(&txn, area, &[("Other", 100)]).await).0;
    set_mode(&txn, id, ProgressMode::Activities).await.unwrap();

    // 2026-12-10 18:00 in Manila: today's update (due 16:30) is late and both days' publication times have passed.
    let now = at("2026-12-10T10:00:00Z");
    let day = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
    assert_eq!(today(now), day);
    assert!(sweep(&txn, now).await.unwrap());
    let ob = "SELECT count(*) AS n FROM cp_obligations WHERE work_item_id = $1";
    assert_eq!(n(&txn, ob, vec![id.into()]).await, 1);
    assert_eq!(n(&txn, ob, vec![counted_by_phases.into()]).await, 0, "only projects counted by activities owe updates");
    assert_eq!(n(&txn, "SELECT count(*) AS n FROM cp_obligations WHERE work_item_id = $1 AND late_at IS NOT NULL AND met_at IS NULL", vec![id.into()]).await, 1);
    let due: DateTime<Utc> = txn.query_one(st("SELECT due_at FROM cp_obligations WHERE work_item_id = $1", vec![id.into()])).await.unwrap().unwrap().try_get("", "due_at").unwrap();
    assert_eq!(due, at("2026-12-10T08:30:00Z"), "due 16:30 in Manila");
    let auto = "SELECT count(*) AS n FROM cp_publications WHERE work_item_id = $1 AND period = 'Daily' AND automatic";
    assert_eq!(n(&txn, auto, vec![id.into()]).await, 2, "yesterday and today, published automatically");

    // Again, and a minute later: nothing new.
    let late_at = "SELECT count(*) AS n FROM cp_obligations WHERE work_item_id = $1 AND late_at = $2";
    sweep(&txn, now).await.unwrap();
    sweep(&txn, at("2026-12-10T10:01:00Z")).await.unwrap();
    assert_eq!(n(&txn, ob, vec![id.into()]).await, 1);
    assert_eq!(n(&txn, auto, vec![id.into()]).await, 2);
    assert_eq!(n(&txn, late_at, vec![id.into(), now.into()]).await, 1, "late is marked once");

    // Sent late: met, and still marked late.
    let by = user(&txn, area).await;
    txn.execute(st(
        "INSERT INTO cp_daily_reports (work_item_id, work_date, state, created_by, submitted_by, submitted_at) VALUES ($1, $2, 'Submitted', $3, $3, $4)",
        vec![id.into(), day.into(), by.into(), at("2026-12-10T10:05:00Z").into()],
    ))
    .await
    .unwrap();
    sweep(&txn, at("2026-12-10T10:06:00Z")).await.unwrap();
    assert_eq!(n(&txn, "SELECT count(*) AS n FROM cp_obligations WHERE work_item_id = $1 AND met_at IS NOT NULL AND late_at IS NOT NULL", vec![id.into()]).await, 1);

    // The next morning, before 16:30: a new obligation, not late yet.
    sweep(&txn, at("2026-12-11T01:00:00Z")).await.unwrap();
    assert_eq!(n(&txn, ob, vec![id.into()]).await, 2);
    assert_eq!(n(&txn, "SELECT count(*) AS n FROM cp_obligations WHERE work_item_id = $1 AND late_at IS NULL", vec![id.into()]).await, 1);
    txn.rollback().await.unwrap();
}

#[tokio::test]
async fn publications_freeze_verified_figures_and_take_new_revisions() {
    let Some((txn, area)) = setup().await else { return };
    let (id, phases) = project(&txn, area, &[("Structure", 100)]).await;
    let act = planned(&txn, id, phases[0], "S1").await;
    set_mode(&txn, id, ProgressMode::Activities).await.unwrap();
    let (rec, ver) = (user(&txn, area).await, user(&txn, area).await);
    let day = NaiveDate::from_ymd_opt(2026, 12, 8).unwrap();
    let entry = |qty: i64, state: &'static str, checker: Option<Uuid>| {
        st(
            "INSERT INTO cp_accomplishments (activity_id, work_item_id, work_date, qty_e4, state, client_event_id, recorded_by, verified_by)
             VALUES ($1, $2, $3, $4, $5, gen_random_uuid(), $6, $7)",
            vec![act.into(), id.into(), day.into(), qty.into(), state.into(), rec.into(), checker.into()],
        )
    };
    txn.execute(entry(40_000, "Verified", Some(ver))).await.unwrap();
    txn.execute(entry(30_000, "Recorded", None)).await.unwrap();
    recalc(&txn, id).await.unwrap();

    let first = publish(&txn, &item(&txn, id).await, Period::Weekly, day, Some(ver)).await.unwrap();
    assert_eq!((first.revision, first.supersedes), (1, None));
    assert_eq!((first.period_start, first.period_end), (NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(), NaiveDate::from_ymd_opt(2026, 12, 13).unwrap()), "Monday to Sunday");
    assert_eq!(first.snapshot.done.len(), 1);
    assert_eq!(first.snapshot.done[0].qty.0, 40_000, "only verified work is published");
    assert_eq!(first.snapshot.progress, 40);
    assert_eq!(first.snapshot.ongoing.len(), 1);

    let second = publish(&txn, &item(&txn, id).await, Period::Weekly, NaiveDate::from_ymd_opt(2026, 12, 13).unwrap(), Some(ver)).await.unwrap();
    assert_eq!((second.revision, second.supersedes), (2, Some(first.id)), "the same week again is a new revision");
    let other = publish(&txn, &item(&txn, id).await, Period::Monthly, day, None).await.unwrap();
    assert_eq!((other.revision, other.automatic, other.period_start), (1, true, NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()));
    assert_eq!(n(&txn, "SELECT count(*) AS n FROM cp_audit_events WHERE work_item_id = $1 AND entity_type = 'publication'", vec![id.into()]).await, 2, "manual publications are audited");

    // A publication is never changed or removed.
    assert!(refused(&txn, st("UPDATE cp_publications SET revision = 9 WHERE id = $1", vec![first.id.into()])).await);
    assert!(refused(&txn, st("DELETE FROM cp_publications WHERE id = $1", vec![first.id.into()])).await);
    txn.rollback().await.unwrap();
}

#[tokio::test]
async fn reports_keep_their_rules_in_the_database() {
    let Some((txn, area)) = setup().await else { return };
    let (id, phases) = project(&txn, area, &[("Structure", 100)]).await;
    let act = planned(&txn, id, phases[0], "S1").await;
    let other = (project(&txn, area, &[("Other", 100)]).await).0;
    let (a, b) = (user(&txn, area).await, user(&txn, area).await);
    let day = NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
    let report = |kind: &'static str, blockers: &'static str, state: &'static str, sent: Option<Uuid>, checked: Option<Uuid>| {
        st(
            "INSERT INTO cp_daily_reports (work_item_id, work_date, day_kind, blockers, state, created_by, submitted_by, verified_by) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            vec![id.into(), day.into(), kind.into(), blockers.into(), state.into(), a.into(), sent.into(), checked.into()],
        )
    };
    assert!(refused(&txn, report("Work", "", "Verified", Some(a), Some(a))).await, "nobody verifies a report they sent");
    assert!(refused(&txn, report("Blocked", "", "Submitted", Some(a), None)).await, "a blocked day says what blocked it");
    assert!(refused(&txn, report("Work", "", "Submitted", None, None)).await, "a sent report has a sender");
    txn.execute(report("Blocked", "", "Draft", None, None)).await.unwrap();
    assert!(refused(&txn, report("Work", "", "Draft", None, None)).await, "one report per project and day");

    let (rid, state, version) = ensure_report(&txn, id, day, b).await.unwrap();
    assert_eq!((state, version), (ReportState::Draft, 1), "an existing report is reused");
    let entry = |project: Uuid, accepted: Option<Uuid>| {
        st(
            "INSERT INTO cp_accomplishments (activity_id, work_item_id, work_date, qty_e4, state, client_event_id, recorded_by, report_id, accepted_by, verified_by)
             VALUES ($1, $2, $3, 10000, 'Recorded', gen_random_uuid(), $4, $5, $6, NULL)",
            vec![act.into(), project.into(), day.into(), a.into(), rid.into(), accepted.into()],
        )
    };
    assert!(refused(&txn, entry(other, None)).await, "an entry belongs to its own project's report");
    assert!(refused(&txn, entry(id, Some(a))).await, "nobody accepts their own work");
    txn.execute(entry(id, None)).await.unwrap();

    let shown = report_of(&txn, id, day).await;
    assert_eq!((shown.state, shown.day_kind, shown.entries.len()), (ReportState::Draft, DayKind::Blocked, 1));
    assert!(shown.entries[0].editable_until.is_some(), "a fresh entry can still be corrected");
    let empty = report_of(&txn, id, day.pred_opt().unwrap()).await;
    assert_eq!((empty.id, empty.version, empty.entries.len()), (None, 0, 0), "a day with nothing saved reads as an empty draft");
    txn.rollback().await.unwrap();
}

async fn report_of(txn: &DatabaseTransaction, id: Uuid, day: NaiveDate) -> DailyReport {
    report(txn, &item(txn, id).await, day, None).await.unwrap()
}

#[tokio::test]
async fn switching_to_activities_retires_only_the_milestones_of_planned_phases() {
    let Some((txn, area)) = setup().await else { return };
    let (id, phases) = project(&txn, area, &[("Dig", 40), ("Pour", 60)]).await;
    txn.execute(st("UPDATE project_phases SET is_completed = true WHERE id = $1", vec![phases[0].into()])).await.unwrap();
    assert_eq!(recalc(&txn, id).await.unwrap(), 40);
    planned(&txn, id, phases[1], "P1").await;

    let live = "SELECT count(*) AS n FROM cp_activities WHERE work_item_id = $1 AND source = 'Phase' AND archived_at IS NULL";
    assert_eq!(set_mode(&txn, id, ProgressMode::Activities).await.unwrap(), 40, "Dig's milestone still counts; Pour is its activity, not started");
    assert_eq!(n(&txn, live, vec![id.into()]).await, 1);
    assert_eq!(n(&txn, "SELECT count(*) AS n FROM cp_activities WHERE phase_id = $1 AND source = 'Phase' AND archived_at IS NOT NULL", vec![phases[1].into()]).await, 1);
    // A phase rename keeps the retired milestone retired.
    txn.execute(st("UPDATE project_phases SET phase_name = 'Pour slab' WHERE id = $1", vec![phases[1].into()])).await.unwrap();
    sync_project(&txn, id).await.unwrap();
    assert_eq!(n(&txn, live, vec![id.into()]).await, 1);

    assert_eq!(set_mode(&txn, id, ProgressMode::Phases).await.unwrap(), 40);
    assert_eq!(n(&txn, live, vec![id.into()]).await, 2, "back to phases: every milestone returns");
    txn.rollback().await.unwrap();
}
