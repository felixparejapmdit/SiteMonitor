//! `backend seed-scale financial`: synthetic Financial projects at a size that makes the lists and the
//! dashboard slow if they are going to be (Phase 20, D-117).
//!
//! Scratch databases only (the `_e2e` rule of `seed-scale`; production refuses the command before connecting).
//! It builds on `backend reset-sample` and creates, through the same service functions the routes call
//! (so the money engine, the stage gate, the audit rows and the project locks all run):
//!
//! - 200 projects, named "Synthetic scale project 001" and up; one in twenty is completed and another one in
//!   twenty audited, by `financial_closeout::closeout`;
//! - 25 BOQ items each (`financial_write::insert_boq`);
//! - 30 purchases each (`financial_purchase::create_purchase`), every one linked to a BOQ item of its own project;
//!   per ten: one Quote, one Deposit (partly paid), one Delivered (partly paid), seven Paid, and the last of
//!   each project's 30 is overpaid by a tenth;
//! - 5 incomes each (`financial_income::create_income`).
//!
//! Charges, receipts and review items are not made. The run is one transaction: the counts are checked
//! and nothing is saved when one is off. Every name is synthetic.

use anyhow::{anyhow, bail, ensure};
use chrono::{Duration, NaiveDate};
use sea_orm::{ConnectionTrait, DatabaseConnection, EntityTrait, TransactionTrait};
use shared::financial::{BatchInput, BoqInput, CloseoutRequest, CloseoutStatus, IncomeInput, ProjectInput, PurchaseInput, BOQ_CATEGORIES};
use shared::money::{Cents, Stage};
use shared::residential::manila_today;
use shared::{AccessOverrides, Permission, User, UserRole};
use uuid::Uuid;

use crate::routes::maint::{count, st};
use crate::services::{financial_closeout, financial_income, financial_purchase, financial_write};
use crate::state::CurrentUser;

pub const PROJECTS: usize = 200;
pub const BOQ_ITEMS: usize = 25;
pub const PURCHASES: usize = 30;
pub const INCOMES: usize = 5;
/// The name every project starts with: a second run is refused when one exists.
pub const PREFIX: &str = "Synthetic scale project";

const UNITS: [&str; 5] = ["pcs", "m", "kg", "lot", "bag"];

fn money(cents: i64) -> String {
    format!("{}.{:02}", cents / 100, cents % 100)
}

pub fn project_input(p: usize) -> ProjectInput {
    ProjectInput {
        name: format!("{PREFIX} {:03}", p + 1),
        client: Some(format!("Synthetic client {:02}", p % 20 + 1)),
        scope: Some("Synthetic scope for load testing".into()),
        start_date: None,
    }
}

pub fn boq_input(p: usize, k: usize) -> BoqInput {
    BoqInput {
        item_name: format!("Synthetic item {:03}-{:02}", p + 1, k + 1),
        category: Some(BOQ_CATEGORIES[k % BOQ_CATEGORIES.len()].to_string()),
        quantity: ((k % 9 + 1) * 10).to_string(),
        unit: Some(UNITS[k % UNITS.len()].to_string()),
        unit_price: money(25_000 + ((p * 7 + k * 13) % 40) as i64 * 2_500),
    }
}

/// What the purchase asks for, and what the stage gate must let it land on.
#[cfg_attr(not(test), allow(dead_code))] // `wanted` and `effective` are read only by the tests
pub struct PurchasePlan {
    pub input: PurchaseInput,
    pub wanted: Stage,
    /// Price minus discount (no charges are made).
    pub effective: Cents,
}

pub fn purchase_plan(p: usize, k: usize, today: NaiveDate, boq: Uuid) -> PurchasePlan {
    let price = 120_000 + ((p * 11 + k * 17) % 60) as i64 * 7_500;
    let discount = if k % 7 == 3 { price / 20 } else { 0 };
    let effective = price - discount;
    let delivery = today - Duration::days(((p * 3 + k * 5) % 300 + 5) as i64);
    let (wanted, down, full, batches) = match k % 10 {
        0 => (Stage::Quote, 0, 0, vec![]),
        1 => (Stage::Deposit, effective * 40 / 100, 0, vec![]),
        2 => (Stage::Delivered, effective * 40 / 100, 0, vec![BatchInput { id: None, quantity: "1".into(), unit: "lot".into(), date: Some(delivery), received: true }]),
        // The last purchase of the project is overpaid by a tenth; the rest of these are paid once, in full.
        _ if k == PURCHASES - 1 => (Stage::Paid, 0, effective + effective / 10, vec![]),
        _ => (Stage::Paid, 0, effective, vec![]),
    };
    let text = |c: i64| if c == 0 { String::new() } else { money(c) };
    PurchasePlan {
        input: PurchaseInput {
            item_name: format!("Synthetic purchase {:03}-{:02}", p + 1, k + 1),
            supplier: format!("Synthetic supplier {:02}", (p + k) % 20 + 1),
            actual: money(price),
            discount: text(discount),
            stage: wanted,
            delivery_date: Some(delivery),
            down: text(down),
            down_date: (down > 0).then(|| delivery - Duration::days(10)),
            full: text(full),
            full_date: (full > 0).then(|| delivery + Duration::days(3)),
            full_includes_charges: false,
            boq_items: vec![boq],
            charges: vec![],
            batches,
            // The rows are near-identical on purpose: the duplicate warning is not what is being measured.
            duplicate_ok: true,
        },
        wanted,
        effective: Cents(effective),
    }
}

/// The stage a save lands on (the pure part of `financial_purchase::land`): the gate must pass and nothing moves back.
#[cfg(test)]
pub fn landed(plan: &PurchasePlan) -> Result<Stage, &'static str> {
    let i = &plan.input;
    let cents = |t: &str| Cents::parse_input(t).unwrap_or(Cents::ZERO);
    let (down, full) = (cents(&i.down), cents(&i.full));
    let received: Vec<bool> = i.batches.iter().map(|b| b.received).collect();
    let stage = shared::money::auto_stage(plan.wanted, down, &received);
    match shared::money::stage_gate(stage, plan.effective, down, full) {
        Some(why) => Err(why),
        None => Ok(stage),
    }
}

pub fn income_input(p: usize, k: usize, today: NaiveDate) -> IncomeInput {
    IncomeInput {
        date: Some(today - Duration::days((30 * (INCOMES - k) + p % 25) as i64)),
        amount: money(2_000_000 + ((p * 3 + k) % 20) as i64 * 250_000),
        source: format!("Synthetic client {:02}", p % 20 + 1),
        category: "Progress billing".into(),
        notes: String::new(),
        duplicate_ok: true,
    }
}

/// The first administrator, with the Financial permissions the routes would need (they are denied by default).
async fn actor(db: &DatabaseConnection) -> anyhow::Result<CurrentUser> {
    let id = crate::services::system_user(db).await?;
    let model = crate::entities::prelude::Users::find_by_id(id).one(db).await?.ok_or_else(|| anyhow!("no accounts: run `backend reset-sample` first"))?;
    let user = crate::convert::user(model).ok_or_else(|| anyhow!("the first administrator's record can't be read"))?;
    ensure!(user.role == UserRole::OfficeAdmin, "the first account is not an Office Admin: run `backend reset-sample` first");
    let granted = vec![Permission::AccessFinancial, Permission::ViewFinancial, Permission::EditFinancial, Permission::ApproveFinancial];
    let permissions = AccessOverrides { granted, revoked: vec![] }.effective(user.role);
    Ok(CurrentUser(User { permissions, ..user }))
}

async fn total(db: &impl ConnectionTrait, table: &str) -> anyhow::Result<i64> {
    // Table names are the literals below.
    Ok(count(db, &format!("SELECT count(*) AS n FROM {table}"), vec![]).await?)
}

pub async fn run(db: &DatabaseConnection) -> anyhow::Result<String> {
    let name = db.query_one(st("SELECT current_database()::text AS n", vec![])).await?.map(|r| r.try_get::<String>("", "n")).transpose()?.unwrap_or_default();
    ensure!(crate::seed_scale::scratch(&name), "refused: seed-scale writes synthetic records only into a scratch database whose name ends in _e2e");
    if count(db, "SELECT count(*) AS n FROM bmp_projects WHERE name LIKE $1", vec![format!("{PREFIX}%").into()]).await? > 0 {
        bail!("this database already has the synthetic Financial projects: run `backend reset-sample` for a fresh one");
    }
    let me = actor(db).await?;
    let today = manila_today(chrono::Utc::now());
    let tables = ["bmp_projects", "bmp_boq_items", "bmp_purchases", "bmp_incomes", "bmp_audit_events"];
    let mut before = vec![];
    for t in tables {
        before.push(total(db, t).await?);
    }

    let txn = db.begin().await?;
    let (mut audited, mut completed) = (0, 0);
    for p in 0..PROJECTS {
        let project = financial_write::create_project(&txn, &me, &project_input(p)).await.map_err(|e| anyhow!("project {}: {e}", p + 1))?;
        let mut items = vec![];
        for k in 0..BOQ_ITEMS {
            items.push(financial_write::insert_boq(&txn, &me, project, None, &boq_input(p, k)).await.map_err(|e| anyhow!("project {} BOQ item {}: {e}", p + 1, k + 1))?);
        }
        for k in 0..PURCHASES {
            let plan = purchase_plan(p, k, today, items[k % BOQ_ITEMS]);
            financial_purchase::create_purchase(&txn, &me, project, &plan.input).await.map_err(|e| anyhow!("project {} purchase {}: {e}", p + 1, k + 1))?;
        }
        for k in 0..INCOMES {
            financial_income::create_income(&txn, &me, project, &income_input(p, k, today)).await.map_err(|e| anyhow!("project {} income {}: {e}", p + 1, k + 1))?;
        }
        // One in twenty is completed (the leftover surplus returned in full), another one in twenty audited.
        let status = match p % 20 {
            0 => Some(CloseoutStatus::Completed),
            10 => Some(CloseoutStatus::Audited),
            _ => None,
        };
        if let Some(status) = status {
            let version = financial_write::project_state(&txn, project).await?.version;
            let req = CloseoutRequest { version, status, returned: String::new(), return_date: None, reference: format!("SYN-RET-{:03}", p + 1), auditor: "Synthetic auditor".into(), notes: String::new() };
            financial_closeout::closeout(&txn, &me, project, &req).await.map_err(|e| anyhow!("project {} closeout: {e}", p + 1))?;
            if status == CloseoutStatus::Completed {
                completed += 1;
            } else {
                audited += 1;
            }
        }
    }
    let want = [PROJECTS, PROJECTS * BOQ_ITEMS, PROJECTS * PURCHASES, PROJECTS * INCOMES];
    let mut out = vec![format!("seeded Financial in {name}:")];
    for (i, t) in tables.iter().enumerate() {
        let made = total(&txn, t).await? - before[i];
        if let Some(w) = want.get(i) {
            ensure!(made == *w as i64, "seed-scale made {made} rows in {t}, expected {w}; nothing was saved");
        }
        out.push(format!("  {t}: +{made}"));
    }
    txn.commit().await?;
    out.push(format!("  of the projects, {completed} completed and {audited} audited"));
    db.execute_unprepared("ANALYZE").await?;
    Ok(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::financial::{validate_boq, validate_income, validate_project, validate_purchase};
    use std::collections::BTreeMap;

    fn day() -> NaiveDate {
        "2026-12-08".parse().unwrap()
    }

    #[test]
    fn every_generated_input_passes_the_validators_the_services_call() {
        let boq = Uuid::from_u128(1);
        for p in [0, 1, 99, PROJECTS - 1] {
            validate_project(&project_input(p)).unwrap_or_else(|e| panic!("project {p}: {e:?}"));
            for k in 0..BOQ_ITEMS {
                validate_boq(&boq_input(p, k)).unwrap_or_else(|e| panic!("BOQ {p}-{k}: {e:?}"));
            }
            for k in 0..PURCHASES {
                let plan = purchase_plan(p, k, day(), boq);
                let v = validate_purchase(&plan.input).unwrap_or_else(|e| panic!("purchase {p}-{k}: {e:?}"));
                assert_eq!(v.money().effective_price().unwrap(), plan.effective, "{p}-{k}: no charges, so the price less the discount");
                assert!(plan.input.delivery_date.unwrap() < day(), "{p}-{k}: delivered in the past");
            }
            for k in 0..INCOMES {
                validate_income(&income_input(p, k, day())).unwrap_or_else(|e| panic!("income {p}-{k}: {e:?}"));
            }
        }
    }

    #[test]
    fn the_stages_land_where_they_were_asked_and_spread_across_the_pipeline() {
        let mut stages: BTreeMap<&str, usize> = BTreeMap::new();
        let (mut overpaid, mut part_paid) = (0, 0);
        for k in 0..PURCHASES {
            let plan = purchase_plan(7, k, day(), Uuid::from_u128(1));
            let stage = landed(&plan).unwrap_or_else(|why| panic!("purchase {k} is refused by the gate: {why}"));
            assert_eq!(stage, plan.wanted, "purchase {k}: no purchase moves on its own or back");
            *stages.entry(stage.as_str()).or_default() += 1;
            let cents = |t: &str| Cents::parse_input(t).unwrap_or(Cents::ZERO).0;
            let paid = cents(&plan.input.down) + cents(&plan.input.full);
            overpaid += (paid > plan.effective.0) as usize;
            part_paid += (paid > 0 && paid < plan.effective.0) as usize;
        }
        assert_eq!(stages, BTreeMap::from([("quote", 3), ("deposit", 3), ("delivered", 3), ("paid", 21)]));
        assert_eq!((overpaid, part_paid), (1, 6), "one overpaid purchase, six partly paid, the rest paid once or not at all");
    }

    #[test]
    fn names_are_unique_and_every_purchase_links_one_boq_item() {
        let mut names = std::collections::HashSet::new();
        for p in 0..PROJECTS {
            assert!(project_input(p).name.starts_with(PREFIX));
            for k in 0..PURCHASES {
                let plan = purchase_plan(p, k, day(), Uuid::from_u128(k as u128));
                assert!(names.insert(plan.input.item_name.clone()), "{}", plan.input.item_name);
                assert_eq!(plan.input.boq_items.len(), 1);
            }
        }
        assert_eq!(names.len(), PROJECTS * PURCHASES);
    }

    #[test]
    fn a_completed_project_is_every_twentieth() {
        assert_eq!((0..PROJECTS).filter(|p| p % 20 == 0).count(), 10);
        assert_eq!((0..PROJECTS).filter(|p| p % 20 == 10).count(), 10);
    }
}
