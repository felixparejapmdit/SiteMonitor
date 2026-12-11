//! Database tests for the materials ledger (Phase 29 / B4). They skip without `SITEMONITOR_TEST_DATABASE_URL`
//! and work in a transaction they roll back. Two reservations racing for the same stock from separate
//! connections are covered end to end in `e2e/tests/75-construction-materials.spec.ts`.

use sea_orm::{DatabaseTransaction, TransactionTrait};
use serde_json::json;
use shared::UserRole;

use super::*;

struct Fixture {
    txn: DatabaseTransaction,
    user: Uuid,
    project: Uuid,
    item: Uuid,
    store: Uuid,
    site: Uuid,
}

async fn setup() -> Option<Fixture> {
    let db = crate::testdb::connect().await?;
    let txn = db.begin().await.unwrap();
    crate::testdb::estate_lock(&txn).await;
    let (map, area, user, project, item, store, site) =
        (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let code = format!("T{}", &item.simple().to_string()[..12].to_uppercase());
    txn.execute_unprepared(&format!(
        "INSERT INTO base_map_versions (id, version_name, orthographic_image_url) VALUES ('{map}', 'Stock test', '');
         INSERT INTO spatial_areas (id, base_map_id, name, zone_class) VALUES ('{area}', '{map}', 'Stock test zone', 'Recreational');
         INSERT INTO work_items (id, area_id, stream, title, description, status, calculated_progress, original_deadline, current_target_deadline,
                                 group_leader_name, group_leader_phone, site_qc_officer_name, site_qc_officer_phone, admin_coordinator_name, admin_coordinator_phone, domain)
         VALUES ('{project}', '{area}', 'CapitalProject', 'Stock test', '', 'InProgress', 0, now(), now(), '', '', '', '', '', '', 'Construction');
         INSERT INTO inv_items (id, code, name, unit) VALUES ('{item}', '{code}', 'Cement', 'bag');
         INSERT INTO inv_locations (id, name, kind) VALUES ('{store}', 'Store {store}', 'Store');
         INSERT INTO inv_locations (id, name, kind, work_item_id) VALUES ('{site}', 'Site {site}', 'Site', '{project}');"
    ))
    .await
    .unwrap();
    txn.execute(st(
        "INSERT INTO users (id, name, role, phone, username, is_active, assigned_area_ids) VALUES ($1, 'Stock test', $2, '', $3, true, $4)",
        vec![user.into(), enc(&UserRole::OfficeAdmin).into(), format!("inv-{user}").into(), json!([area]).into()],
    ))
    .await
    .unwrap();
    Some(Fixture { txn, user, project, item, store, site })
}

fn q(n: i64) -> Qty {
    Qty(n * 10_000)
}

impl Fixture {
    fn movement(&self, kind: MovementKind, n: i64) -> MovementInput {
        MovementInput {
            client_event_id: Uuid::new_v4(),
            kind,
            item_id: self.item,
            location_id: self.store,
            to_location_id: None,
            work_item_id: kind.needs_project().then_some(self.project),
            activity_id: None,
            plan_id: None,
            reservation_id: None,
            bmp_batch_id: None,
            qty: q(n),
            reason: if kind.needs_reason() { "Counted".into() } else { String::new() },
        }
    }

    async fn post(&self, m: &MovementInput) -> AppResult<(Uuid, bool)> {
        post(&self.txn, m, self.user).await
    }

    async fn ok(&self, kind: MovementKind, n: i64) {
        self.post(&self.movement(kind, n)).await.unwrap();
    }

    /// The balance of one bucket, all projects together.
    async fn bal(&self, location: Uuid, b: Bucket) -> i64 {
        let row = self
            .txn
            .query_one(st(
                "SELECT COALESCE(SUM(qty_e4), 0)::bigint AS n FROM inv_balances WHERE item_id = $1 AND location_id = $2 AND bucket = $3",
                vec![self.item.into(), location.into(), enc(&b).into()],
            ))
            .await
            .unwrap()
            .unwrap();
        row.try_get::<i64>("", "n").unwrap() / 10_000
    }

    /// Replays the ledger and compares it with the balances, row by row.
    async fn ledger_matches(&self) {
        let rows = self
            .txn
            .query_all(st(
                "WITH moves AS (
                     SELECT location_id AS loc, from_bucket AS bucket, CASE WHEN from_bucket IN ('Issued','Consumed') THEN work_item_id END AS wi, -qty_e4 AS d
                     FROM inv_movements WHERE item_id = $1 AND from_bucket IS NOT NULL
                     UNION ALL
                     SELECT COALESCE(to_location_id, location_id), to_bucket, CASE WHEN to_bucket IN ('Issued','Consumed') THEN work_item_id END, qty_e4
                     FROM inv_movements WHERE item_id = $1 AND to_bucket IS NOT NULL),
                 ledger AS (SELECT loc, bucket, COALESCE(wi, '00000000-0000-0000-0000-000000000000') AS wi, SUM(d)::bigint AS n FROM moves GROUP BY 1, 2, 3)
                 SELECT l.loc, l.bucket, l.n, b.qty_e4 FROM ledger l
                 FULL JOIN (SELECT * FROM inv_balances WHERE item_id = $1 AND qty_e4 <> 0) b
                   ON b.location_id = l.loc AND b.bucket = l.bucket AND b.work_item_id = l.wi
                 WHERE l.n IS DISTINCT FROM b.qty_e4 AND NOT (l.n = 0 AND b.qty_e4 IS NULL)",
                vec![self.item.into()],
            ))
            .await
            .unwrap();
        assert!(rows.is_empty(), "{} balance rows disagree with the ledger", rows.len());
    }
}

#[tokio::test]
async fn the_ledger_and_the_balances_always_agree() {
    let Some(f) = setup().await else { return };
    use MovementKind::*;
    f.ok(Receipt, 120).await;
    f.ok(Accept, 100).await;
    f.ok(Reject, 20).await;
    f.ok(Issue, 40).await;
    f.ok(Consume, 25).await;
    f.ok(Return, 5).await;
    f.ok(AdjustDown, 3).await;
    f.ok(AdjustUp, 1).await;
    let mut t = f.movement(Transfer, 10);
    t.to_location_id = Some(f.site);
    f.post(&t).await.unwrap();

    assert_eq!(f.bal(f.store, Bucket::Quarantine).await, 0);
    assert_eq!(f.bal(f.store, Bucket::Rejected).await, 20);
    assert_eq!(f.bal(f.store, Bucket::OnHand).await, 100 - 40 + 5 - 3 + 1 - 10);
    assert_eq!(f.bal(f.store, Bucket::Issued).await, 40 - 25 - 5);
    assert_eq!(f.bal(f.store, Bucket::Consumed).await, 25);
    assert_eq!(f.bal(f.site, Bucket::OnHand).await, 10);
    f.ledger_matches().await;

    // Nothing goes below zero: the refusal names the shortfall and changes nothing.
    let err = f.post(&f.movement(Consume, 11)).await.unwrap_err();
    assert!(matches!(&err, AppError::Conflict(m) if m.contains("short by 1 bag")), "{err:?}");
    let err = f.post(&f.movement(Accept, 1)).await.unwrap_err();
    assert!(matches!(err, AppError::Conflict(_)));
    f.ledger_matches().await;

    // The ledger is append-only.
    assert!(f.txn.execute_unprepared("SAVEPOINT s; UPDATE inv_movements SET qty_e4 = 1").await.is_err());
}

#[tokio::test]
async fn reserved_stock_stays_with_its_project() {
    let Some(f) = setup().await else { return };
    use MovementKind::*;
    f.ok(AdjustUp, 100).await;
    let res = |n| ReservationInput { item_id: f.item, location_id: f.store, requirement_id: None, qty: q(n) };
    let held = reserve(&f.txn, &res(80), f.project, f.user).await.unwrap();
    let err = reserve(&f.txn, &res(60), f.project, f.user).await.unwrap_err();
    assert!(matches!(&err, AppError::Conflict(m) if m.contains("short by 40 bag")), "{err:?}");

    // Only the 20 free bags may leave without the reservation.
    for kind in [Issue, AdjustDown] {
        let err = f.post(&f.movement(kind, 21)).await.unwrap_err();
        assert!(matches!(&err, AppError::Conflict(m) if m.contains("short by 1 bag")), "{kind:?}: {err:?}");
    }
    let mut t = f.movement(Transfer, 21);
    t.to_location_id = Some(f.site);
    assert!(f.post(&t).await.is_err());

    // Issuing against the reservation uses the held stock and closes it when all of it is out.
    let mut i = f.movement(Issue, 50);
    i.reservation_id = Some(held);
    f.post(&i).await.unwrap();
    let r = one_reservation(&f.txn, held).await.unwrap();
    assert_eq!((r.issued, r.state), (q(50), ReservationState::Active));
    let mut over = f.movement(Issue, 31);
    over.reservation_id = Some(held);
    assert!(f.post(&over).await.is_err());
    let mut rest = f.movement(Issue, 30);
    rest.reservation_id = Some(held);
    f.post(&rest).await.unwrap();
    assert_eq!(one_reservation(&f.txn, held).await.unwrap().state, ReservationState::Issued);

    // Releasing frees what is left.
    let other = reserve(&f.txn, &res(15), f.project, f.user).await.unwrap();
    assert!(f.post(&f.movement(Issue, 10)).await.is_err());
    release(&f.txn, other, 1).await.unwrap();
    f.ok(Issue, 10).await;
    assert!(release(&f.txn, other, 2).await.is_err(), "a closed reservation can't be released again");
    let row = stock(&f.txn).await.unwrap().into_iter().find(|s| s.item_id == f.item && s.location_id == f.store).unwrap();
    assert_eq!((row.on_hand, row.reserved, row.free, row.issued), (q(10), q(0), q(10), q(90)));
    f.ledger_matches().await;
}

#[tokio::test]
async fn a_repeated_event_is_recorded_once() {
    let Some(f) = setup().await else { return };
    let m = f.movement(MovementKind::AdjustUp, 7);
    let (first, new) = f.post(&m).await.unwrap();
    let (again, new_again) = f.post(&m).await.unwrap();
    assert!(new && !new_again);
    assert_eq!(first, again);
    assert_eq!(f.bal(f.store, Bucket::OnHand).await, 7);

    // Rules a request can break are refused before anything moves.
    let mut bad = f.movement(MovementKind::AdjustDown, 1);
    bad.reason.clear();
    assert!(matches!(f.post(&bad).await, Err(AppError::BadRequest(_))));
    let mut bad = f.movement(MovementKind::Transfer, 1);
    bad.to_location_id = Some(f.store);
    assert!(matches!(f.post(&bad).await, Err(AppError::BadRequest(_))));
    let mut bad = f.movement(MovementKind::Issue, 1);
    bad.work_item_id = None;
    assert!(matches!(f.post(&bad).await, Err(AppError::BadRequest(_))));
}

#[tokio::test]
async fn the_lookahead_counts_only_what_is_held_at_the_site() {
    let Some(f) = setup().await else { return };
    let today = NaiveDate::from_ymd_opt(2027, 1, 4).unwrap();
    let need = f
        .txn
        .query_one(st(
            "INSERT INTO cp_material_requirements (work_item_id, item_id, qty_e4, required_on) VALUES ($1, $2, $3, $4) RETURNING id",
            vec![f.project.into(), f.item.into(), q(30).0.into(), (today + chrono::Duration::days(5)).into()],
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get::<Uuid>("", "id")
        .unwrap();
    let projects = [(f.project, "Stock test".to_string())];
    let row = |rows: Vec<LookaheadRow>| rows.into_iter().find(|r| r.requirement_id == need);
    assert!(row(lookahead(&f.txn, &projects, today, 3).await.unwrap()).is_none(), "outside a 3-day window");
    let r = row(lookahead(&f.txn, &projects, today, 7).await.unwrap()).unwrap();
    assert_eq!((r.readiness, r.shortfall), (Readiness::Short, q(30)));

    // Stock held at the shared store doesn't count; held at the project's site does.
    f.ok(MovementKind::AdjustUp, 30).await;
    let at = |loc| ReservationInput { item_id: f.item, location_id: loc, requirement_id: Some(need), qty: q(30) };
    let store_hold = reserve(&f.txn, &at(f.store), f.project, f.user).await.unwrap();
    assert_eq!(row(lookahead(&f.txn, &projects, today, 7).await.unwrap()).unwrap().readiness, Readiness::Short);
    release(&f.txn, store_hold, 1).await.unwrap();
    let mut t = f.movement(MovementKind::Transfer, 30);
    t.to_location_id = Some(f.site);
    f.post(&t).await.unwrap();
    reserve(&f.txn, &at(f.site), f.project, f.user).await.unwrap();
    let r = row(lookahead(&f.txn, &projects, today, 7).await.unwrap()).unwrap();
    assert_eq!((r.readiness, r.reserved, r.shortfall), (Readiness::Ready, q(30), q(0)));
    assert!(r.conditional);
}

/// Construction never reads a price: no materials query or type names a `_cents` column.
#[test]
fn the_materials_code_reads_no_prices() {
    for (name, src) in [
        ("services/inventory.rs", include_str!("inventory.rs")),
        ("routes/materials.rs", include_str!("../routes/materials.rs")),
        ("shared/src/materials.rs", include_str!("../../../shared/src/materials.rs")),
    ] {
        assert!(!src.contains("_cents"), "{name} mentions a price column");
    }
}

#[test]
fn readiness_counts_ordered_stock_due_in_time() {
    let day = |d| NaiveDate::from_ymd_opt(2027, 2, d).unwrap();
    let plan = |state, expected: Option<u32>, delivered: i64| Plan {
        id: Uuid::nil(),
        requirement_id: Uuid::nil(),
        qty: q(10),
        lead_time_days: 5,
        inspection_days: 1,
        buffer_days: 1,
        state,
        requested_by: None,
        requested_by_name: None,
        approved_by_name: None,
        expected_on: expected.map(day),
        bmp_purchase_id: None,
        purchase_label: None,
        delivered: q(delivered),
        reason: String::new(),
        order_by: day(13),
        conditional: true,
        version: 1,
    };
    let req = |plans| Requirement {
        id: Uuid::nil(),
        work_item_id: Uuid::nil(),
        activity_id: None,
        activity_code: None,
        item_id: Uuid::nil(),
        item_code: "C".into(),
        item_name: "Cement".into(),
        unit: "bag".into(),
        qty: q(10),
        required_on: day(20),
        bmp_boq_item_id: None,
        boq_name: None,
        notes: String::new(),
        reserved: q(0),
        plans,
        version: 1,
    };
    assert_eq!(assess(&req(vec![]), day(1)).1, Readiness::Short);
    assert_eq!(assess(&req(vec![plan(PlanState::Ordered, Some(18), 0)]), day(1)), (q(10), Readiness::Incoming, None));
    assert_eq!(assess(&req(vec![plan(PlanState::Ordered, Some(18), 4)]), day(1)).1, Readiness::AtRisk, "delivered but not yet reserved");
    assert_eq!(assess(&req(vec![plan(PlanState::Ordered, Some(25), 0)]), day(1)).1, Readiness::AtRisk, "due too late");
    assert_eq!(assess(&req(vec![plan(PlanState::Requested, None, 0)]), day(1)), (q(0), Readiness::AtRisk, Some(day(13))));
    assert_eq!(assess(&req(vec![plan(PlanState::Requested, None, 0)]), day(14)).1, Readiness::Short, "the order-by date passed");
    assert_eq!(assess(&req(vec![plan(PlanState::Cancelled, None, 0)]), day(1)).1, Readiness::Short);
}
