//! Database tests for construction progress (Phase 26 / B1). They skip without `SITEMONITOR_TEST_DATABASE_URL`,
//! work in a transaction they roll back, and take the estate lock.

use sea_orm::{ConnectionTrait, DatabaseTransaction, TransactionTrait};
use serde_json::json;
use shared::access::CONSTRUCTION_PROGRESS;
use shared::{AccessOverrides, Permission, User, UserRole};

use super::*;
use crate::state::CurrentUser;

async fn setup() -> Option<(DatabaseTransaction, Uuid)> {
    let db = crate::testdb::connect().await?;
    let txn = db.begin().await.unwrap();
    crate::testdb::estate_lock(&txn).await;
    let (map, area) = (Uuid::new_v4(), Uuid::new_v4());
    txn.execute_unprepared(&format!(
        "INSERT INTO base_map_versions (id, version_name, orthographic_image_url) VALUES ('{map}', 'Construction test', '');
         INSERT INTO spatial_areas (id, base_map_id, name, zone_class) VALUES ('{area}', '{map}', 'Construction test zone', 'Recreational');"
    ))
    .await
    .unwrap();
    Some((txn, area))
}

/// A construction project with `phases` (name, weight, done) and a stored percentage; no milestones yet,
/// like a project from before migration 36 or from an older package.
async fn project(txn: &DatabaseTransaction, area: Uuid, phases: &[(&str, i32, bool)], status: &str, progress: i32) -> (Uuid, Vec<Uuid>) {
    let id = Uuid::new_v4();
    txn.execute(st(
        "INSERT INTO work_items (id, area_id, stream, title, description, status, calculated_progress, original_deadline, current_target_deadline,
                                 group_leader_name, group_leader_phone, site_qc_officer_name, site_qc_officer_phone, admin_coordinator_name, admin_coordinator_phone, domain)
         VALUES ($1, $2, 'CapitalProject', 'Construction test', '', $3, $4, now(), now(), '', '', '', '', '', '', 'Construction')",
        vec![id.into(), area.into(), status.into(), progress.into()],
    ))
    .await
    .unwrap();
    let mut ids = vec![];
    for (i, (name, weight, done)) in phases.iter().enumerate() {
        let pid = Uuid::new_v4();
        txn.execute(st(
            "INSERT INTO project_phases (id, work_item_id, phase_name, order_index, weight_percentage, is_completed) VALUES ($1, $2, $3, $4, $5, $6)",
            vec![pid.into(), id.into(), (*name).into(), (i as i32 + 1).into(), (*weight).into(), (*done).into()],
        ))
        .await
        .unwrap();
        ids.push(pid);
    }
    (id, ids)
}

async fn n(txn: &DatabaseTransaction, sql: &str, values: Vec<sea_orm::Value>) -> i64 {
    txn.query_one(st(sql, values)).await.unwrap().unwrap().try_get::<i64>("", "n").unwrap()
}

async fn int(txn: &DatabaseTransaction, sql: &str, values: Vec<sea_orm::Value>) -> i32 {
    txn.query_one(st(sql, values)).await.unwrap().unwrap().try_get::<i32>("", "n").unwrap()
}

/// A real account (accomplishments reference it), signed in with exactly `granted` on top of the role.
async fn person(txn: &DatabaseTransaction, role: UserRole, granted: &[Permission], area: Uuid) -> CurrentUser {
    let id = Uuid::new_v4();
    txn.execute(st(
        "INSERT INTO users (id, name, role, phone, username, is_active, assigned_area_ids) VALUES ($1, $2, $3, '', $4, true, $5)",
        vec![id.into(), format!("Cp {role:?}").into(), crate::convert::enc(&role).into(), format!("cp-test-{id}").into(), json!([area]).into()],
    ))
    .await
    .unwrap();
    let mut u: User = serde_json::from_value(json!({ "id": id, "name": "Cp", "role": role, "phone": "", "username": "", "assigned_area_ids": [area] })).unwrap();
    u.permissions = AccessOverrides { granted: granted.to_vec(), revoked: vec![] }.effective(role);
    CurrentUser(u)
}

#[tokio::test]
async fn the_backfill_keeps_every_percentage_and_runs_once() {
    let Some((txn, area)) = setup().await else { return };
    let (p1, _) = project(&txn, area, &[("Dig", 40, true), ("Pour", 60, false)], "InProgress", 40).await;
    let (p2, _) = project(&txn, area, &[("A", 10, true), ("B", 25, true), ("C", 35, false), ("D", 20, false), ("E", 10, false)], "InProgress", 35).await;
    let (p3, _) = project(&txn, area, &[("Only", 100, true)], "PendingSignOff", 99).await;
    let (p4, _) = project(&txn, area, &[("Done", 100, true)], "CompletedAndArchived", 100).await;
    let all = [p1, p2, p3, p4];
    let mut before = vec![];
    for id in all {
        before.push(int(&txn, "SELECT calculated_progress AS n FROM work_items WHERE id = $1", vec![id.into()]).await);
    }
    let ids = format!("'{p1}', '{p2}', '{p3}', '{p4}'");

    sync_all(&txn).await.unwrap();
    for (id, phases) in [(p1, 2), (p2, 5), (p3, 1), (p4, 1)] {
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM cp_activities WHERE work_item_id = $1 AND source = 'Phase' AND method = 'Milestone'", vec![id.into()]).await, phases);
    }
    for (id, was) in all.iter().zip(&before) {
        assert_eq!(int(&txn, "SELECT calculated_progress AS n FROM work_items WHERE id = $1", vec![(*id).into()]).await, *was, "the backfill changes no shown percentage");
    }
    assert_eq!(int(&txn, "SELECT verified_progress_e4 AS n FROM work_items WHERE id = $1", vec![p2.into()]).await, 35 * 10_000);
    assert_eq!(int(&txn, "SELECT accepted_progress_e4 AS n FROM work_items WHERE id = $1", vec![p2.into()]).await, 0);
    assert_eq!(int(&txn, "SELECT accepted_progress_e4 AS n FROM work_items WHERE id = $1", vec![p4.into()]).await, 100 * 10_000, "a signed-off project is accepted");

    // Run again (a restore, a sample load): nothing new, nothing changed.
    let versions = n(&txn, &format!("SELECT COALESCE(SUM(version), 0)::bigint AS n FROM cp_activities WHERE work_item_id IN ({ids})"), vec![]).await;
    sync_all(&txn).await.unwrap();
    assert_eq!(n(&txn, &format!("SELECT count(*) AS n FROM cp_activities WHERE work_item_id IN ({ids})"), vec![]).await, 9);
    assert_eq!(n(&txn, &format!("SELECT COALESCE(SUM(version), 0)::bigint AS n FROM cp_activities WHERE work_item_id IN ({ids})"), vec![]).await, versions);

    // The one writer agrees with what was shown, for both modes.
    for (id, was) in all.iter().zip(&before) {
        assert_eq!(recalc(&txn, *id).await.unwrap() as i32, *was, "recalc reproduces the legacy percentage");
    }
    txn.execute(st("UPDATE work_items SET progress_mode = 'Activities' WHERE id = $1", vec![p2.into()])).await.unwrap();
    assert_eq!(recalc(&txn, p2).await.unwrap(), 35, "the phase milestones give the same roll-up");
    txn.rollback().await.unwrap();
}

#[tokio::test]
async fn versions_rise_on_real_changes_only() {
    let Some((txn, area)) = setup().await else { return };
    let (id, phases) = project(&txn, area, &[("Dig", 100, false)], "InProgress", 0).await;
    let version = |table: &'static str, id: Uuid| st(&format!("SELECT version AS n FROM {table} WHERE id = $1"), vec![id.into()]);
    let read = |s: Statement| async { txn.query_one(s).await.unwrap().unwrap().try_get::<i32>("", "n").unwrap() };
    assert_eq!(read(version("work_items", id)).await, 1);
    txn.execute(st("UPDATE work_items SET title = title WHERE id = $1", vec![id.into()])).await.unwrap();
    assert_eq!(read(version("work_items", id)).await, 1, "a write that changes nothing keeps the version");
    txn.execute(st("UPDATE work_items SET title = 'Renamed' WHERE id = $1", vec![id.into()])).await.unwrap();
    assert_eq!(read(version("work_items", id)).await, 2);
    txn.execute(st("UPDATE project_phases SET phase_name = 'Excavate' WHERE id = $1", vec![phases[0].into()])).await.unwrap();
    assert_eq!(read(version("project_phases", phases[0])).await, 2);
    // The milestone follows the phase's name, and keeps its stable code.
    sync_project(&txn, id).await.unwrap();
    let code = txn.query_one(st("SELECT code, name FROM cp_activities WHERE phase_id = $1", vec![phases[0].into()])).await.unwrap().unwrap();
    assert_eq!(code.try_get::<String>("", "name").unwrap(), "Excavate");
    assert!(code.try_get::<String>("", "code").unwrap().starts_with("PH-"));
    // A category only on construction projects.
    let sp = txn.begin().await.unwrap();
    assert!(sp.execute_unprepared(&format!("UPDATE work_items SET stream = 'RoutineMaintenance', category = 'Renovation' WHERE id = '{id}'")).await.is_err());
    sp.rollback().await.unwrap();
    txn.rollback().await.unwrap();
}

#[tokio::test]
async fn activities_roll_up_and_recorded_work_keeps_its_rules() {
    let Some((txn, area)) = setup().await else { return };
    let (id, phases) = project(&txn, area, &[("Structure", 100, false)], "InProgress", 0).await;
    sync_project(&txn, id).await.unwrap();
    // Replace the milestone by five measured activities weighted 10/25/35/20/10.
    txn.execute(st("UPDATE cp_activities SET archived_at = now() WHERE work_item_id = $1", vec![id.into()])).await.unwrap();
    let mut acts = vec![];
    for (i, w) in [10i64, 25, 35, 20, 10].iter().enumerate() {
        let row = txn
            .query_one(st(
                "INSERT INTO cp_activities (work_item_id, phase_id, source, code, name, unit, method, planned_qty_e4, weight_e4, order_index)
                 VALUES ($1, $2, 'Plan', $3, 'Work', 'm²', 'Quantity', 100000, $4, $5) RETURNING id",
                vec![id.into(), phases[0].into(), format!("A{i}").into(), (w * E4).into(), (i as i32).into()],
            ))
            .await
            .unwrap()
            .unwrap();
        acts.push(row.try_get::<Uuid>("", "id").unwrap());
    }
    let rec = person(&txn, UserRole::SiteMonitor, &[], area).await;
    let ver = person(&txn, UserRole::OfficeAdmin, &[], area).await;
    let record = |activity: Uuid, qty: i64, state: &'static str, reverses: Option<Uuid>, reason: &'static str, by: Uuid, checker: Option<Uuid>| {
        st(
            "INSERT INTO cp_accomplishments (activity_id, work_item_id, work_date, qty_e4, state, reverses_id, reason, client_event_id, recorded_by, verified_by)
             VALUES ($1, $2, CURRENT_DATE, $3, $4, $5, $6, gen_random_uuid(), $7, $8) RETURNING id",
            vec![activity.into(), id.into(), qty.into(), state.into(), reverses.into(), reason.into(), by.into(), checker.into()],
        )
    };
    let (r, v) = (rec.0.id, Some(ver.0.id));
    txn.query_one(record(acts[0], 100_000, "Verified", None, "", r, v)).await.unwrap();
    txn.query_one(record(acts[1], 100_000, "Verified", None, "", r, v)).await.unwrap();
    let c = txn.query_one(record(acts[2], 60_000, "Verified", None, "", r, v)).await.unwrap().unwrap().try_get::<Uuid>("", "id").unwrap();
    txn.query_one(record(acts[3], 50_000, "Recorded", None, "", r, None)).await.unwrap();

    // Still counted by phases: the recorded work changes nothing yet.
    assert_eq!(recalc(&txn, id).await.unwrap(), 0);
    txn.execute(st("UPDATE work_items SET progress_mode = 'Activities' WHERE id = $1", vec![id.into()])).await.unwrap();
    assert_eq!(recalc(&txn, id).await.unwrap(), 56, "the 56% example, verified");
    assert_eq!(int(&txn, "SELECT physical_progress_e4 AS n FROM work_items WHERE id = $1", vec![id.into()]).await, 66 * 10_000, "physical counts the unverified 50% of D");

    // The rules the database itself holds.
    let refused = |s: Statement| async {
        let sp = txn.begin().await.unwrap();
        let failed = sp.execute(s).await.is_err();
        sp.rollback().await.unwrap();
        failed
    };
    assert!(refused(record(acts[4], 10_000, "Verified", None, "", r, Some(r))).await, "nobody verifies their own work");
    assert!(refused(record(acts[4], 10_000, "Verified", None, "", r, None)).await, "verified needs a verifier");
    assert!(refused(record(acts[2], -30_000, "Verified", Some(c), "", r, v)).await, "a reversal needs a reason");
    assert!(refused(record(acts[2], -30_000, "Verified", None, "Failed inspection", r, v)).await, "a negative entry must reverse one");
    let event = Uuid::new_v4();
    let with_event = |e: Uuid| {
        st(
            "INSERT INTO cp_accomplishments (activity_id, work_item_id, work_date, qty_e4, state, client_event_id, recorded_by) VALUES ($1, $2, CURRENT_DATE, 1, 'Recorded', $3, $4)",
            vec![acts[4].into(), id.into(), e.into(), r.into()],
        )
    };
    txn.execute(with_event(event)).await.unwrap();
    assert!(refused(with_event(event)).await, "a repeated event is refused");
    let other_project = project(&txn, area, &[("Other", 100, false)], "InProgress", 0).await.0;
    assert!(
        refused(st(
            "INSERT INTO cp_accomplishments (activity_id, work_item_id, work_date, qty_e4, state, client_event_id, recorded_by) VALUES ($1, $2, CURRENT_DATE, 1, 'Recorded', gen_random_uuid(), $3)",
            vec![acts[4].into(), other_project.into(), r.into()],
        ))
        .await,
        "work is recorded against the activity's own project"
    );

    // A failed inspection reverses 3 of C's 6: 56 − 35 × 0.3 = 45.5, shown as 45.
    txn.query_one(record(acts[2], -30_000, "Verified", Some(c), "Failed inspection", r, v)).await.unwrap();
    assert_eq!(recalc(&txn, id).await.unwrap(), 45);
    // More than planned is refused by the roll-up, and nothing is stored.
    txn.query_one(record(acts[0], 10_000, "Verified", None, "", r, v)).await.unwrap();
    assert!(matches!(recalc(&txn, id).await, Err(AppError::BadRequest(_))));
    assert_eq!(int(&txn, "SELECT calculated_progress AS n FROM work_items WHERE id = $1", vec![id.into()]).await, 45);
    // Recorded work is never deleted with its phase or project.
    assert!(refused(st("DELETE FROM work_items WHERE id = $1", vec![id.into()])).await);
    txn.rollback().await.unwrap();
}

#[tokio::test]
async fn the_audit_trail_is_append_only() {
    let Some((txn, area)) = setup().await else { return };
    let (id, _) = project(&txn, area, &[("Dig", 100, false)], "InProgress", 0).await;
    let who = person(&txn, UserRole::OfficeAdmin, &[], area).await;
    audit(&txn, who.0.id, Some(id), "activity", None, "created", "Test".into(), "", None, Some(json!({ "a": 1 }))).await.unwrap();
    for change in ["UPDATE cp_audit_events SET summary = 'x'", "DELETE FROM cp_audit_events"] {
        let sp = txn.begin().await.unwrap();
        assert!(sp.execute_unprepared(change).await.is_err(), "{change}");
        sp.rollback().await.unwrap();
    }
    txn.rollback().await.unwrap();
}

#[tokio::test]
async fn project_teams_decide_who_reaches_a_project() {
    let Some((txn, area)) = setup().await else { return };
    let (id, _) = project(&txn, area, &[("Dig", 100, false)], "InProgress", 0).await;
    let reader: Vec<Permission> = vec![Permission::AccessConstruction, Permission::ViewConstructionProgress];
    let admin = person(&txn, UserRole::OfficeAdmin, &CONSTRUCTION_PROGRESS, area).await;
    let staff = person(&txn, UserRole::OfficeStaff, &reader, area).await;
    let other = person(&txn, UserRole::OfficeStaff, &reader, area).await;
    let outsider = person(&txn, UserRole::OfficeStaff, &[Permission::AccessConstruction], area).await;
    let vip = person(&txn, UserRole::VipClient, &CONSTRUCTION_PROGRESS, area).await;
    let reach = |u: &CurrentUser, need: ProjectRole| {
        let u = CurrentUser(u.0.clone());
        let txn = &txn;
        async move { require_project(txn, &u, id, need).await.map(|_| ()) }
    };

    assert!(reach(&admin, ProjectRole::Manager).await.is_ok(), "people who manage projects reach every team");
    assert!(reach(&staff, ProjectRole::Viewer).await.is_ok(), "no team yet: workspace and zone decide reading");
    assert!(matches!(reach(&staff, ProjectRole::Encoder).await, Err(AppError::Forbidden(_))), "but not changing");
    assert!(matches!(reach(&outsider, ProjectRole::Viewer).await, Err(AppError::Forbidden(_))), "the workspace alone is not enough");
    assert!(reach(&vip, ProjectRole::Viewer).await.is_err(), "D9: not the owner yet");

    txn.execute(st("INSERT INTO cp_project_members (work_item_id, user_id, role) VALUES ($1, $2, 'Encoder')", vec![id.into(), other.0.id.into()])).await.unwrap();
    assert!(matches!(reach(&staff, ProjectRole::Viewer).await, Err(AppError::Forbidden(_))), "with a team, only its members");
    assert!(reach(&other, ProjectRole::Encoder).await.is_ok());
    assert!(matches!(reach(&other, ProjectRole::Manager).await, Err(AppError::Forbidden(_))));

    let mut elsewhere = CurrentUser(other.0.clone());
    elsewhere.0.assigned_area_ids = vec![];
    assert!(require_project(&txn, &elsewhere, id, ProjectRole::Viewer).await.is_err(), "a member outside the project's zones is still kept out");
    let task = Uuid::new_v4();
    txn.execute(st(
        "INSERT INTO work_items (id, area_id, stream, title, description, status, original_deadline, current_target_deadline, group_leader_name, group_leader_phone,
                                 site_qc_officer_name, site_qc_officer_phone, admin_coordinator_name, admin_coordinator_phone, domain)
         VALUES ($1, $2, 'RoutineMaintenance', 'Upkeep', '', 'InProgress', now(), now(), '', '', '', '', '', '', 'Maintenance')",
        vec![task.into(), area.into()],
    ))
    .await
    .unwrap();
    let mut both = CurrentUser(admin.0.clone());
    both.0.permissions.push(Permission::AccessMaintenance);
    assert!(matches!(require_project(&txn, &both, task, ProjectRole::Viewer).await, Err(AppError::NotFound(_))), "only construction projects have plans");
    txn.rollback().await.unwrap();
}

#[tokio::test]
async fn the_projects_list_shows_exactly_the_projects_each_person_reaches() {
    let Some((txn, area)) = setup().await else { return };
    let (open, _) = project(&txn, area, &[("Dig", 100, false)], "InProgress", 0).await;
    let (teamed, _) = project(&txn, area, &[("Dig", 60, true), ("Pour", 40, false)], "InProgress", 60).await;
    let (done, _) = project(&txn, area, &[("Only", 100, true)], "CompletedAndArchived", 100).await;
    let ours = [open, teamed, done];
    let reader: Vec<Permission> = vec![Permission::AccessConstruction, Permission::ViewConstructionProgress];
    let people = [
        person(&txn, UserRole::OfficeAdmin, &CONSTRUCTION_PROGRESS, area).await,
        person(&txn, UserRole::OfficeStaff, &reader, area).await,
        person(&txn, UserRole::OfficeStaff, &reader, area).await,
        person(&txn, UserRole::SiteMonitor, &reader, area).await,
        person(&txn, UserRole::OfficeStaff, &[Permission::AccessConstruction], area).await,
        person(&txn, UserRole::VipClient, &CONSTRUCTION_PROGRESS, area).await,
    ];
    txn.execute(st("INSERT INTO cp_project_members (work_item_id, user_id, role) VALUES ($1, $2, 'Viewer')", vec![teamed.into(), people[2].0.id.into()])).await.unwrap();
    let mut away = CurrentUser(people[3].0.clone());
    away.0.assigned_area_ids = vec![];
    let mut everyone: Vec<CurrentUser> = people.iter().map(|u| CurrentUser(u.0.clone())).collect();
    everyone.push(away);
    for u in &everyone {
        let mut expected = std::collections::BTreeSet::new();
        for id in ours {
            if require_project(&txn, u, id, ProjectRole::Viewer).await.is_ok() {
                expected.insert(id);
            }
        }
        let listed: std::collections::BTreeSet<Uuid> = if u.0.can(Permission::ViewConstructionProgress) {
            crate::routes::construction_portfolio::rows(&txn, u).await.unwrap().into_iter().map(|r| r.id).filter(|id| ours.contains(id)).collect()
        } else {
            Default::default()
        };
        assert_eq!(listed, expected, "{:?} with {} zones", u.0.role, u.0.assigned_area_ids.len());
    }
    let admin_rows = crate::routes::construction_portfolio::rows(&txn, &people[0]).await.unwrap();
    let row = admin_rows.iter().find(|r| r.id == teamed).unwrap();
    assert_eq!((row.phases_total, row.phases_done, row.current_phase.as_deref(), row.progress), (2, 1, Some("Pour"), 60));
    assert_eq!(row.category, ProjectCategory::Construction);
    txn.rollback().await.unwrap();
}

#[tokio::test]
async fn a_template_adds_its_activities_only_to_matching_phases() {
    let Some((txn, area)) = setup().await else { return };
    let admin = person(&txn, UserRole::OfficeAdmin, &CONSTRUCTION_PROGRESS, area).await;
    let template: Uuid = txn
        .query_one(st("INSERT INTO cp_templates (slug, version, name, category, created_by) VALUES ($1, 1, 'Test house', 'Construction', $2) RETURNING id",
            vec![format!("t-{}", &Uuid::new_v4().simple().to_string()[..8]).into(), admin.0.id.into()]))
        .await.unwrap().unwrap().try_get("", "id").unwrap();
    for (i, (phase, weight, code, method, planned)) in [("Ground", 40, "EXC", "Quantity", 500_000i64), ("Ground", 40, "BKF", "Milestone", 10_000), ("Frame", 60, "COL", "Quantity", 120_000)].iter().enumerate() {
        txn.execute(st(
            "INSERT INTO cp_template_items (template_id, order_index, phase_name, phase_weight, code, name, unit, method, planned_qty_e4, weight_e4)
             VALUES ($1, $2, $3, $4, $5, $5, 'm3', $6, $7, 500000)",
            vec![template.into(), (i as i32 + 1).into(), (*phase).into(), (*weight).into(), (*code).into(), (*method).into(), (*planned).into()],
        ))
        .await
        .unwrap();
    }
    let (id, phases) = project(&txn, area, &[("Ground", 40, false), ("Frame", 60, false)], "Planning", 0).await;
    sync_project(&txn, id).await.unwrap();
    let wrong = [(phases[0], "Ground".to_string(), 50u8), (phases[1], "Frame".to_string(), 50u8)];
    assert!(matches!(apply_template(&txn, admin.0.id, id, template, &wrong).await, Err(AppError::BadRequest(_))), "phases must match the template");
    let right = [(phases[0], "Ground".to_string(), 40u8), (phases[1], "Frame".to_string(), 60u8)];
    apply_template(&txn, admin.0.id, id, template, &right).await.unwrap();
    assert_eq!(n(&txn, "SELECT COUNT(*) AS n FROM cp_activities WHERE work_item_id = $1 AND source = 'Plan'", vec![id.into()]).await, 3);
    assert_eq!(n(&txn, "SELECT COUNT(*) AS n FROM cp_activities WHERE work_item_id = $1 AND source = 'Phase'", vec![id.into()]).await, 2, "milestones stay");
    assert_eq!(n(&txn, "SELECT COUNT(*) AS n FROM cp_audit_events WHERE work_item_id = $1 AND action = 'applied'", vec![id.into()]).await, 1);
    assert_eq!(recalc(&txn, id).await.unwrap(), 0, "still counted by phases");
    txn.execute(st("UPDATE cp_templates SET active = false WHERE id = $1", vec![template.into()])).await.unwrap();
    let (other, more) = project(&txn, area, &[("Ground", 40, false), ("Frame", 60, false)], "Planning", 0).await;
    let again = [(more[0], "Ground".to_string(), 40u8), (more[1], "Frame".to_string(), 60u8)];
    assert!(apply_template(&txn, admin.0.id, other, template, &again).await.is_err(), "retired versions are not offered");
    txn.rollback().await.unwrap();
}
