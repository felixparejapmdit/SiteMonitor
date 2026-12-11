//! `backend seed-scale residential`: synthetic Residential records at a Service 5-like size, to measure the
//! Residential overview, the work list, equipment and alerts (Phase 20, D-117).
//!
//! Scratch databases only (the `_e2e` rule of `seed-scale`; production refuses the command before connecting).
//! It builds on `backend reset-sample`: it needs the sample's guards, technicians and activity types, and an
//! account besides the first administrator (to verify work). It makes, in one transaction:
//!
//! - 12 zones ("Zone 01" and up) and 50 rooms in each ("Room 07-031"): the only direct inserts, because no
//!   service makes zones or rooms (the import does, and it would reconcile the sample estate);
//! - 3 pieces of equipment in every room (`residential_assets::insert_native`), 300 of them with an end-of-life
//!   date that has passed (150) or is within the warning days (150);
//! - one zone-wide access approval per zone, and one access request for about each thirteenth work order
//!   (`residential_access::create_in` and `respond_in`: a third pending, approved and denied);
//! - 2,000 work orders (`residential_work::create_in`) spread over the last 12 months, 3 tasks each, moved through
//!   their lifecycle by `transition_in` and `task_done_in` as two people would: 45% closed, 15% verified,
//!   10% submitted, and 5% each in progress, assigned, planned, draft, blocked and deferred;
//! - 60 replacement requests on equipment, left at every stage up to the purchase order;
//! - the alert sweep (`residential_alerts::sweep`), which raises one end-of-life alert for each of those 300
//!   pieces, and 120 of them acknowledged or assigned (`alert_move_in`).
//!
//! Every order's own moves stamp the transaction's start; one UPDATE then moves the order's timestamps and its
//! tasks' to its scheduled day (the audit rows keep their real time: they are append-only). Names are synthetic.
//! A second run is refused by the zone prefix.

use anyhow::{anyhow, bail, ensure};
use chrono::{Duration, NaiveDate, Utc};
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use serde_json::{json, Value};
use shared::residential::manila_today;
use shared::residential_assets::*;
use shared::residential_work::*;
use uuid::Uuid;

use crate::routes::maint::residential_access::{create_in as access_create, respond_in as access_respond};
use crate::routes::maint::residential_assets::insert_native;
use crate::routes::maint::residential_replace as replace;
use crate::routes::maint::residential_watch::alert_move_in;
use crate::routes::maint::residential_work::{create_in as order_create, task_done_in, transition_in};
use crate::routes::maint::{count, st, Scope};
use crate::services::{residential_alerts, vault};

pub const ZONES: usize = 12;
pub const ROOMS_PER_ZONE: usize = 50;
pub const PER_ROOM: usize = 3;
pub const EQUIPMENT: usize = ZONES * ROOMS_PER_ZONE * PER_ROOM;
pub const ORDERS: usize = 2000;
pub const TASKS_PER_ORDER: usize = 3;
pub const REPLACEMENTS: usize = 60;
/// A zone's `source_id` starts with this: a second run is refused when one exists.
pub const ZONE_PREFIX: &str = "SCALE-ZONE-";

const CATEGORIES: [&str; 5] = ["hvac", "plumbing", "electrical", "lighting", "safety"];

pub fn zone_source(z: usize) -> String {
    format!("{ZONE_PREFIX}{:02}", z + 1)
}

pub fn zone_name(z: usize) -> String {
    format!("Zone {:02}", z + 1)
}

pub fn room_label(z: usize, r: usize) -> String {
    format!("Room {:02}-{:03}", z + 1, r + 1)
}

/// The equipment's place: its zone, room and number in the room.
pub fn equipment_at(g: usize) -> (usize, usize, usize) {
    (g / (ROOMS_PER_ZONE * PER_ROOM), g / PER_ROOM % ROOMS_PER_ZONE, g % PER_ROOM)
}

/// Every sixth piece alerts: half of those past their end of life, half within the warning days.
pub fn eol_date(g: usize, today: NaiveDate) -> NaiveDate {
    match (g % 6, g % 12) {
        (0, 0) => today - Duration::days(10 + (g % 200) as i64),
        (0, _) => today + Duration::days(3 + (g % 25) as i64),
        _ => today + Duration::days(400 + (g % 1500) as i64),
    }
}

pub fn equipment_spec(g: usize, today: NaiveDate) -> EquipmentSpec {
    let (z, r, n) = equipment_at(g);
    EquipmentSpec {
        label: format!("Equipment {:02}-{:03}-{}", z + 1, r + 1, n + 1),
        category: Some(CATEGORIES[g % CATEGORIES.len()].into()),
        brand: Some(format!("Synthetic brand {}", g % 9 + 1)),
        serial_or_batch: Some(format!("SN-SYN-{:05}", g + 1)),
        quantity: Some(1),
        status: "ok".into(),
        install_date: Some(today - Duration::days(4000)),
        eol_date: Some(eol_date(g, today)),
        lifespan_days: Some(3650),
        installed_by: String::new(),
        notes: String::new(),
        parts: vec![],
    }
}

/// The scheduled day of work order `i`: 365 days back to today, oldest first.
pub fn scheduled(i: usize, today: NaiveDate) -> NaiveDate {
    today - Duration::days(364 - (i * 365 / ORDERS) as i64)
}

/// The moves after Draft that take work order `i` to its place in the mix (every 20 orders: 9 closed, 3 verified,
/// 2 submitted, one each in progress, assigned, planned, draft, blocked and deferred).
pub fn path(i: usize) -> Vec<WorkLifecycle> {
    use WorkLifecycle::*;
    match i % 20 {
        0..=5 | 17..=19 => vec![Planned, Assigned, InProgress, Submitted, Verified, Closed],
        6..=8 => vec![Planned, Assigned, InProgress, Submitted, Verified],
        9 | 10 => vec![Planned, Assigned, InProgress, Submitted],
        11 => vec![Planned, Assigned, InProgress],
        12 => vec![Planned, Assigned],
        13 => vec![Planned],
        14 => vec![],
        15 => vec![Planned, Blocked],
        _ => vec![Planned, Deferred],
    }
}

pub fn reason(to: WorkLifecycle) -> Option<String> {
    match to {
        WorkLifecycle::Blocked => Some("Synthetic: waiting for a part".into()),
        WorkLifecycle::Deferred => Some("Synthetic: moved to next month".into()),
        _ => None,
    }
}

/// How many of an order's tasks are ticked once it is in progress: one while it is, all of them from Submitted on.
pub fn ticked(path: &[WorkLifecycle]) -> usize {
    if path.contains(&WorkLifecycle::Submitted) {
        TASKS_PER_ORDER
    } else if path.contains(&WorkLifecycle::InProgress) {
        1
    } else {
        0
    }
}

pub fn task_labels(i: usize) -> Vec<String> {
    (1..=TASKS_PER_ORDER).map(|t| format!("Synthetic task {:04}-{t}", i + 1)).collect()
}

/// The technicians of order `i` (one or two, never the same twice).
pub fn crew(i: usize, technicians: &[Uuid]) -> Vec<Uuid> {
    let mut out = vec![technicians[i % technicians.len()]];
    let second = technicians[(i + 1) % technicians.len()];
    if i % 2 == 0 && !out.contains(&second) {
        out.push(second);
    }
    out
}

/// What the replacement request `k` reaches (every sixth: submitted, approved, rejected, forwarded, PO confirmed, cancelled).
pub fn replacement_target(k: usize) -> ReplacementStage {
    use ReplacementStage::*;
    [Submitted, Approved, Rejected, Forwarded, PoConfirmed, Cancelled][k % 6]
}

/// The steps from Submitted to `target`.
pub fn replacement_steps(target: ReplacementStage) -> Vec<ReplacementStage> {
    use ReplacementStage::*;
    match target {
        Submitted => vec![],
        Approved => vec![Approved],
        Rejected => vec![Rejected],
        Forwarded => vec![Approved, Forwarded],
        PoConfirmed => vec![Approved, Forwarded, PoConfirmed],
        _ => vec![Cancelled],
    }
}

/// The accounts that act: the first administrator and one other active account (who verifies work).
async fn accounts(db: &impl ConnectionTrait) -> anyhow::Result<(Uuid, Uuid)> {
    let first = crate::services::system_user(db).await?;
    let second = db.query_one(st("SELECT id FROM users WHERE is_active AND id <> $1 ORDER BY username LIMIT 1", vec![first.into()])).await?;
    let second: Uuid = second.ok_or_else(|| anyhow!("no second active account: run `backend reset-sample` first"))?.try_get("", "id")?;
    Ok((first, second))
}

async fn ids(db: &impl ConnectionTrait, sql: &str) -> anyhow::Result<Vec<Uuid>> {
    Ok(db.query_all(st(sql, vec![])).await?.iter().map(|r| r.try_get("", "id")).collect::<Result<Vec<Uuid>, sea_orm::DbErr>>()?)
}

async fn one(db: &impl ConnectionTrait, sql: &str, id: Uuid) -> anyhow::Result<i32> {
    Ok(db.query_one(st(sql, vec![id.into()])).await?.ok_or_else(|| anyhow!("a row went missing"))?.try_get("", "version")?)
}

const TABLES: [&str; 9] = ["res_zones", "res_rooms", "res_equipment", "res_work_orders", "res_work_order_tasks", "res_access_requests", "res_replacement_requests", "res_alerts", "res_audit_events"];

async fn totals(db: &impl ConnectionTrait) -> anyhow::Result<Vec<i64>> {
    let mut out = vec![];
    for t in TABLES {
        // Table names are the literals above.
        out.push(count(db, &format!("SELECT count(*) AS n FROM {t}"), vec![]).await?);
    }
    Ok(out)
}

pub async fn run(db: &DatabaseConnection) -> anyhow::Result<String> {
    let name = db.query_one(st("SELECT current_database()::text AS n", vec![])).await?.map(|r| r.try_get::<String>("", "n")).transpose()?.unwrap_or_default();
    ensure!(crate::seed_scale::scratch(&name), "refused: seed-scale writes synthetic records only into a scratch database whose name ends in _e2e");
    if count(db, "SELECT count(*) AS n FROM res_zones WHERE source_id LIKE $1", vec![format!("{ZONE_PREFIX}%").into()]).await? > 0 {
        bail!("this database already has the synthetic Residential zones: run `backend reset-sample` for a fresh one");
    }
    let (a1, a2) = accounts(db).await?;
    let guards = ids(db, "SELECT id FROM res_people WHERE kind = 'Guard' ORDER BY active DESC, source_key LIMIT 1").await?;
    let technicians = ids(db, "SELECT id FROM res_people WHERE kind = 'Technician' ORDER BY active DESC, source_key LIMIT 12").await?;
    let activities = ids(db, "SELECT id FROM res_activity_types ORDER BY sort_order NULLS LAST, source_id").await?;
    ensure!(!guards.is_empty() && !technicians.is_empty(), "the sample Residential data has no guard or technician: run `backend reset-sample` first");
    let guard = guards[0];
    let today = manila_today(Utc::now());
    let scope = Scope { areas: vec![], allowed: None };
    let before = totals(db).await?;
    let before_rules: Vec<(String, i64)> = rule_counts(db).await?;

    let txn = db.begin().await?;
    // Zones and rooms.
    let (mut zones, mut rooms) = (vec![], vec![vec![]; ZONES]);
    for z in 0..ZONES {
        let id: Uuid = txn
            .query_one(st("INSERT INTO res_zones (source_id, name, level, sort_order, historical) VALUES ($1, $2, 'Synthetic', $3, false) RETURNING id", vec![zone_source(z).into(), zone_name(z).into(), (1000 + z as i32).into()]))
            .await?
            .ok_or_else(|| anyhow!("a zone was not saved"))?
            .try_get("", "id")?;
        zones.push(id);
        for r in 0..ROOMS_PER_ZONE {
            let sealed = vault::seal(&Value::String(room_label(z, r))).map_err(|e| anyhow!("{e}"))?;
            let room: Uuid = txn
                .query_one(st("INSERT INTO res_rooms (zone_code, zone_id, label_sealed, sort_order) VALUES ($1, $2, $3, $4) RETURNING id", vec![zone_source(z).into(), id.into(), sealed.into(), (r as i32 + 1).into()]))
                .await?
                .ok_or_else(|| anyhow!("a room was not saved"))?
                .try_get("", "id")?;
            rooms[z].push(room);
        }
    }
    // Equipment, three to a room.
    let mut equipment = vec![];
    for g in 0..EQUIPMENT {
        let (z, r, _) = equipment_at(g);
        equipment.push(insert_native(&txn, a1, zones[z], Some(rooms[z][r]), &equipment_spec(g, today), Utc::now()).await.map_err(|e| anyhow!("equipment {}: {e}", g + 1))?);
    }
    // The zone-wide approvals that let work start.
    for (z, zone) in zones.iter().enumerate() {
        let now = Utc::now();
        let new = AccessNew { scope: AccessScope::Zone, work_order_id: None, zone_id: Some(*zone), guard_id: Some(guard), window_start: None, window_end: None, expires_at: None, notes: String::new() };
        let id = access_create(&txn, a1, &scope, &new, now).await.map_err(|e| anyhow!("zone {} approval: {e}", z + 1))?;
        access_respond(&txn, a1, &scope, id, &AccessRespond { decision: AccessDecision::Approved, guard_id: None, responded_at: now, notes: String::new(), version: 1 }, now).await.map_err(|e| anyhow!("zone {} approval: {e}", z + 1))?;
    }
    // Work orders.
    let mut made = vec![];
    let mut per_order_requests = 0;
    for i in 0..ORDERS {
        let (z, steps) = (i % ZONES, path(i));
        let n_rooms = 1 + i % 3;
        let new = WorkOrderNew {
            zone_id: zones[z],
            activity_type_id: (!activities.is_empty()).then(|| activities[i % activities.len()]),
            scheduled_date: Some(scheduled(i, today)),
            estimated_minutes: Some(60 + (i % 6) as i32 * 30),
            zone_wide: false,
            room_ids: (0..n_rooms).map(|r| rooms[z][(i / ZONES + r) % ROOMS_PER_ZONE]).collect(),
            task_labels: task_labels(i),
            assignee_ids: crew(i, &technicians),
            notes: String::new(),
            reporter: String::new(),
        };
        let mut view = order_create(&txn, a1, &scope, &new).await.map_err(|e| anyhow!("work order {}: {e}", i + 1))?;
        made.push(view.id);
        if i % 13 == 0 {
            let now = Utc::now();
            let request = AccessNew { scope: AccessScope::WorkOrder, work_order_id: Some(view.id), zone_id: None, guard_id: Some(guard), window_start: None, window_end: None, expires_at: None, notes: String::new() };
            let id = access_create(&txn, a1, &scope, &request, now).await.map_err(|e| anyhow!("work order {} access request: {e}", i + 1))?;
            // A third stays pending, a third is approved, a third is denied.
            let decision = [AccessDecision::Pending, AccessDecision::Approved, AccessDecision::Denied][i / 13 % 3];
            if decision != AccessDecision::Pending {
                access_respond(&txn, a1, &scope, id, &AccessRespond { decision, guard_id: None, responded_at: now, notes: String::new(), version: 1 }, now).await.map_err(|e| anyhow!("work order {} access answer: {e}", i + 1))?;
            }
            per_order_requests += 1;
        }
        for to in &steps {
            let (actor, can_verify) = if *to == WorkLifecycle::Verified { (a2, true) } else { (a1, false) };
            let req = TransitionRequest { to: *to, reason: reason(*to), version: view.version };
            view = transition_in(&txn, actor, can_verify, &scope, view.id, &req).await.map_err(|e| anyhow!("work order {} to {}: {e}", i + 1, to.key()))?;
            if *to == WorkLifecycle::InProgress {
                for task in view.tasks.clone().iter().take(ticked(&steps)) {
                    view = task_done_in(&txn, a1, &scope, view.id, task.id).await.map_err(|e| anyhow!("work order {} task: {e}", i + 1))?;
                }
            }
        }
    }
    // The orders' own timestamps go to their scheduled days.
    txn.execute(st(
        "UPDATE res_work_orders SET entered_at = LEAST(now(), (scheduled_date - 3)::timestamptz + interval '9 hours'), \
         actual_start = CASE WHEN actual_start IS NOT NULL THEN LEAST(now(), scheduled_date::timestamptz + interval '8 hours') END, \
         actual_end = CASE WHEN actual_end IS NOT NULL THEN LEAST(now(), scheduled_date::timestamptz + interval '16 hours') END, \
         submitted_at = CASE WHEN submitted_at IS NOT NULL THEN LEAST(now(), scheduled_date::timestamptz + interval '17 hours') END, \
         verified_at = CASE WHEN verified_at IS NOT NULL THEN LEAST(now(), scheduled_date::timestamptz + interval '2 days') END \
         WHERE id IN (SELECT jsonb_array_elements_text($1::jsonb)::uuid)",
        vec![json!(made).into()],
    ))
    .await?;
    txn.execute(st(
        "UPDATE res_work_order_tasks t SET done_at = LEAST(now(), w.scheduled_date::timestamptz + interval '12 hours') FROM res_work_orders w \
         WHERE w.id = t.work_order_id AND t.done_at IS NOT NULL AND w.id IN (SELECT jsonb_array_elements_text($1::jsonb)::uuid)",
        vec![json!(made).into()],
    ))
    .await?;
    // Replacement requests, each as far as its place in the mix.
    for k in 0..REPLACEMENTS {
        let now = Utc::now();
        let device = equipment[30 * k + 1];
        let id = replace::create_in(&txn, a1, &scope, &ReplacementNew { device_id: device, scope: ReplacementScope::Whole, part_name: None, reason: "Synthetic: worn out".into() }, now).await.map_err(|e| anyhow!("replacement {}: {e}", k + 1))?;
        for to in replacement_steps(replacement_target(k)) {
            let version = one(&txn, "SELECT version FROM res_replacement_requests WHERE id = $1", id).await?;
            let moved = match to {
                ReplacementStage::Approved => replace::decide_in(&txn, a1, &scope, id, &ReplacementDecide { approve: true, notes: String::new(), version }, now).await,
                ReplacementStage::Rejected => replace::decide_in(&txn, a1, &scope, id, &ReplacementDecide { approve: false, notes: "Synthetic: not needed".into(), version }, now).await,
                ReplacementStage::Forwarded => replace::forward_in(&txn, a1, &scope, id, &StepRequest { version }, now).await,
                ReplacementStage::PoConfirmed => replace::po_in(&txn, a1, &scope, id, &PoRequest { po_reference: format!("PO-SYN-{:04}", k + 1), confirmed_at: now, version }, now).await,
                _ => replace::cancel_in(&txn, a1, &scope, id, &CancelRequest { reason: "Synthetic: no longer needed".into(), version }, now).await,
            };
            moved.map_err(|e| anyhow!("replacement {} to {}: {e}", k + 1, to.key()))?;
        }
    }
    // The alerts: the sweep raises one end-of-life alert for each piece that is past or near its date.
    residential_alerts::sweep(&txn, Utc::now()).await.map_err(|e| anyhow!("alert sweep: {e}"))?;
    let alerts = ids(
        &txn,
        &format!(
            "SELECT a.id AS id FROM res_alerts a JOIN res_equipment e ON e.id = a.entity_id JOIN res_zones z ON z.id = e.zone_id WHERE a.rule = 'Eol' AND z.source_id LIKE '{ZONE_PREFIX}%' ORDER BY a.id"
        ),
    )
    .await?;
    ensure!(alerts.len() == EQUIPMENT / 6, "the sweep raised {} end-of-life alerts for the synthetic equipment, expected {}; nothing was saved", alerts.len(), EQUIPMENT / 6);
    for (j, id) in alerts.iter().enumerate() {
        // Every fifth is acknowledged and every fifth assigned; the rest stay open (a resolved one would be reopened by the next sweep).
        let (to, owner) = match j % 5 {
            0 => (AlertLifecycle::Acknowledged, None),
            1 => (AlertLifecycle::Assigned, Some(a1)),
            _ => continue,
        };
        alert_move_in(&txn, a1, &scope, *id, to, &ActionRequest { version: 1, note: String::new(), owner_user_id: owner }).await.map_err(|e| anyhow!("alert {j}: {e}"))?;
    }
    // Counts, before anything is saved.
    let after = totals(&txn).await?;
    let want = [ZONES, ZONES * ROOMS_PER_ZONE, EQUIPMENT, ORDERS, ORDERS * TASKS_PER_ORDER, ZONES + per_order_requests, REPLACEMENTS];
    let mut out = vec![format!("seeded Residential in {name}:")];
    for (i, t) in TABLES.iter().enumerate() {
        let made = after[i] - before[i];
        if let Some(w) = want.get(i) {
            ensure!(made == *w as i64, "seed-scale made {made} rows in {t}, expected {w}; nothing was saved");
        }
        out.push(format!("  {t}: +{made}"));
    }
    let after_rules = rule_counts(&txn).await?;
    for (rule, n) in &after_rules {
        let was = before_rules.iter().find(|(r, _)| r == rule).map_or(0, |(_, n)| *n);
        out.push(format!("  alerts, {rule}: +{}", n - was));
    }
    txn.commit().await?;
    db.execute_unprepared("ANALYZE").await?;
    Ok(out.join("\n"))
}

async fn rule_counts(db: &impl ConnectionTrait) -> anyhow::Result<Vec<(String, i64)>> {
    db.query_all(st("SELECT rule, count(*) AS n FROM res_alerts GROUP BY rule ORDER BY rule", vec![]))
        .await?
        .iter()
        .map(|r| Ok((r.try_get("", "rule")?, r.try_get("", "n")?)))
        .collect::<Result<Vec<(String, i64)>, sea_orm::DbErr>>()
        .map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn today() -> NaiveDate {
        "2026-12-08".parse().unwrap()
    }

    #[test]
    fn every_order_follows_the_lifecycle_rules_and_the_mix_is_as_described() {
        let (a1, a2) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut ends: BTreeMap<&str, usize> = BTreeMap::new();
        for i in 0..ORDERS {
            let steps = path(i);
            let (mut from, mut submitted_by) = (WorkLifecycle::Draft, None);
            for to in &steps {
                let (actor, can_verify) = if *to == WorkLifecycle::Verified { (a2, true) } else { (a1, false) };
                let why = reason(*to).unwrap_or_default();
                check_transition(from, *to, &why, actor, submitted_by, can_verify).unwrap_or_else(|e| panic!("order {i}: {e}"));
                if *to == WorkLifecycle::Submitted {
                    submitted_by = Some(a1);
                }
                from = *to;
            }
            assert!(ticked(&steps) <= TASKS_PER_ORDER);
            assert_eq!(steps.contains(&WorkLifecycle::InProgress), ticked(&steps) > 0, "tasks are ticked only while in progress or later");
            *ends.entry(from.key()).or_default() += 1;
        }
        let want = [("Assigned", 100), ("Blocked", 100), ("Closed", 900), ("Deferred", 100), ("Draft", 100), ("InProgress", 100), ("Planned", 100), ("Submitted", 200), ("Verified", 300)];
        assert_eq!(ends, BTreeMap::from(want));
    }

    #[test]
    fn dates_spread_over_the_last_year_and_crews_are_never_empty_or_doubled() {
        assert_eq!(scheduled(0, today()), today() - Duration::days(364));
        assert_eq!(scheduled(ORDERS - 1, today()), today());
        assert!((0..ORDERS).all(|i| scheduled(i, today()) <= today() && scheduled(i, today()) >= today() - Duration::days(364)));
        let techs: Vec<Uuid> = (1..=3).map(Uuid::from_u128).collect();
        for pool in [&techs[..1], &techs[..2], &techs[..]] {
            for i in 0..ORDERS {
                let c = crew(i, pool);
                assert!(!c.is_empty() && c.len() <= 2 && (c.len() == 1 || c[0] != c[1]), "{i}");
            }
        }
        assert_eq!(task_labels(0).len(), 3);
    }

    #[test]
    fn equipment_is_in_range_and_300_pieces_alert() {
        let (mut passed, mut soon) = (0, 0);
        for g in 0..EQUIPMENT {
            let (z, r, n) = equipment_at(g);
            assert!(z < ZONES && r < ROOMS_PER_ZONE && n < PER_ROOM);
            let spec = equipment_spec(g, today());
            assert!(spec.install_date.unwrap() < spec.eol_date.unwrap(), "{g}: installed before its end of life");
            assert!(!spec.label.trim().is_empty() && spec.label.chars().count() <= 200);
            match eol_state(spec.eol_date, today(), shared::residential::EOL_WARNING_DAYS) {
                Some(EolState::Passed) => passed += 1,
                Some(EolState::Soon) => soon += 1,
                None => {}
            }
        }
        assert_eq!((passed, soon), (150, 150));
        assert_eq!(EQUIPMENT / 6, 300);
        assert_eq!(equipment_at(EQUIPMENT - 1), (ZONES - 1, ROOMS_PER_ZONE - 1, PER_ROOM - 1));
        assert_eq!((zone_name(6).as_str(), room_label(6, 30).as_str()), ("Zone 07", "Room 07-031"));
    }

    #[test]
    fn replacement_requests_follow_the_pipeline_and_the_alert_moves_are_allowed() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut ends = BTreeMap::new();
        for k in 0..REPLACEMENTS {
            let mut from = ReplacementStage::Submitted;
            for to in replacement_steps(replacement_target(k)) {
                let reason = if matches!(to, ReplacementStage::Rejected | ReplacementStage::Cancelled) { "Synthetic: a reason" } else { "" };
                check_replacement_move(from, to, reason, a, None).unwrap_or_else(|e| panic!("request {k}: {e}"));
                from = to;
            }
            *ends.entry(from.key()).or_insert(0) += 1;
            assert!(30 * k + 1 < EQUIPMENT && (30 * k + 1) % 6 != 0, "a replacement's device is not one of the alerting pieces");
        }
        assert_eq!(ends.values().sum::<i32>(), 60);
        assert!(ends.values().all(|n| *n == 10), "{ends:?}");
        check_alert_move(AlertLifecycle::Open, AlertLifecycle::Acknowledged, "", a, None).unwrap();
        check_alert_move(AlertLifecycle::Open, AlertLifecycle::Assigned, "", a, None).unwrap();
        check_alert_move(AlertLifecycle::Resolved, AlertLifecycle::Verified, "", b, Some(a)).unwrap();
    }
}
