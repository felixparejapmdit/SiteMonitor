//! The Financial ledger (D-87; BMP-249, 675, 1024-M03), the audit-trail read (D-88) and the restore
//! request (D-89). The ledger is one pure builder so the server, the tests and the page agree: the
//! page only filters its result, and a filter never changes a balance.

use std::cmp::Ordering;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::financial::{IncomeRow, PurchaseRow};
use crate::money::{self, Cents, MoneyError, PurchaseLine};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerChildKind {
    Down,
    Full,
    Charge,
    /// The difference that makes the children add up to what the engine says was paid.
    Adjustment,
}

/// One payment of a purchase. `amount` is money out (a refund is negative); `balance` is the running balance after it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerChild {
    /// `<purchase>-down`, `<purchase>-full`, the charge's id, or `<purchase>-adj`.
    pub id: String,
    pub kind: LedgerChildKind,
    pub label: String,
    pub date: Option<NaiveDate>,
    pub amount: Cents,
    pub balance: Cents,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerGroupKind {
    Income,
    Purchase,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerGroup {
    pub kind: LedgerGroupKind,
    pub id: Uuid,
    /// An income's date, or a purchase's delivery date.
    pub date: Option<NaiveDate>,
    /// An income's amount, or a purchase's effective price.
    pub amount: Cents,
    /// What was paid on a purchase (zero for an income).
    pub paid: Cents,
    pub description: String,
    pub counterparty: Option<String>,
    pub category: Option<String>,
    pub files: u32,
    /// The balance after the group's last child (an income: after the income).
    pub balance: Cents,
    pub children: Vec<LedgerChild>,
}

/// The figures of the Purchases summary and the dashboard, for the same rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerSummary {
    pub income: Cents,
    pub disbursed: Cents,
    pub pending: Cents,
    pub cash: Cents,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ledger {
    /// Newest first (date descending, then creation time descending, then id); undated groups come last.
    pub groups: Vec<LedgerGroup>,
    pub summary: LedgerSummary,
}

struct Item {
    date: Option<NaiveDate>,
    /// Incomes (0) come before payments (1) on the same date.
    rank: u8,
    created: DateTime<Utc>,
    id: String,
    group: usize,
    amount: Cents,
    child: Option<LedgerChild>,
}

fn by_date(a: Option<NaiveDate>, b: Option<NaiveDate>) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// Adds a payment line unless it is zero.
fn push(kids: &mut Vec<LedgerChild>, id: String, kind: LedgerChildKind, label: &str, date: Option<NaiveDate>, amount: Cents) {
    if amount.0 != 0 {
        kids.push(LedgerChild { id, kind, label: label.to_string(), date, amount, balance: Cents::ZERO });
    }
}

fn stage_label(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn text(t: &Option<String>) -> Option<String> {
    t.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string)
}

/// Builds the ledger of a project from its purchases and incomes (D-87). The running balance covers the
/// whole history in this order: date (undated last), incomes before payments, the record's creation time, the entry's id.
pub fn ledger(purchases: &[PurchaseRow], incomes: &[IncomeRow]) -> Result<Ledger, MoneyError> {
    let mut groups: Vec<LedgerGroup> = vec![];
    let mut created: Vec<DateTime<Utc>> = vec![];
    let mut items: Vec<Item> = vec![];
    let mut lines = vec![];
    let mut income_amounts = vec![];
    for i in incomes {
        let amount = i.amount.as_ref().map_or(Cents::ZERO, |a| Cents(a.cents));
        income_amounts.push(amount);
        let group = groups.len();
        groups.push(LedgerGroup {
            kind: LedgerGroupKind::Income,
            id: i.id,
            date: i.date,
            amount,
            paid: Cents::ZERO,
            description: "Income".into(),
            counterparty: text(&i.source),
            category: text(&i.category),
            files: i.files.len() as u32,
            balance: Cents::ZERO,
            children: vec![],
        });
        created.push(i.created_at);
        if amount.0 != 0 {
            items.push(Item { date: i.date, rank: 0, created: i.created_at, id: i.id.to_string(), group, amount, child: None });
        }
    }
    for p in purchases {
        let m = p.money();
        let (pay, effective) = (m.payment()?, m.effective_price()?);
        let day = p.delivery_date;
        let mut kids: Vec<LedgerChild> = vec![];
        push(&mut kids, format!("{}-down", p.id), LedgerChildKind::Down, "Down payment", p.down_date.or(day), pay.down);
        push(&mut kids, format!("{}-full", p.id), LedgerChildKind::Full, "Full payment", p.full_date.or(day), pay.full_excl_charges);
        for (c, mc) in p.charges.iter().zip(m.charges.iter()).filter(|(_, mc)| mc.is_paid()) {
            push(&mut kids, c.id.to_string(), LedgerChildKind::Charge, &c.description, c.date.or(day), mc.amount);
        }
        let diff = pay.total.checked_sub(Cents::sum(kids.iter().map(|k| k.amount))?)?;
        push(&mut kids, format!("{}-adj", p.id), LedgerChildKind::Adjustment, "Adjustment", p.full_date.or(day), diff);
        let group = groups.len();
        groups.push(LedgerGroup {
            kind: LedgerGroupKind::Purchase,
            id: p.id,
            date: p.delivery_date,
            amount: effective,
            paid: pay.total,
            description: p.item_name.clone(),
            counterparty: text(&p.supplier),
            category: p.stage.map(|s| stage_label(s.as_str())),
            files: p.files.len() as u32,
            balance: Cents::ZERO,
            children: vec![],
        });
        created.push(p.created_at);
        for k in kids {
            items.push(Item { date: k.date, rank: 1, created: p.created_at, id: k.id.clone(), group, amount: k.amount, child: Some(k) });
        }
        lines.push(PurchaseLine { id: p.id.to_string(), name: p.item_name.clone(), money: m });
    }

    items.sort_by(|a, b| by_date(a.date, b.date).then(a.rank.cmp(&b.rank)).then(a.created.cmp(&b.created)).then(a.id.cmp(&b.id)));
    let mut balance = Cents::ZERO;
    let mut prefix: Vec<(Option<NaiveDate>, Cents)> = vec![];
    let mut known = vec![false; groups.len()];
    for it in items {
        balance = if it.rank == 0 { balance.checked_add(it.amount)? } else { balance.checked_sub(it.amount)? };
        prefix.push((it.date, balance));
        match it.child {
            Some(mut k) => {
                k.balance = balance;
                groups[it.group].children.push(k);
            }
            None => {
                groups[it.group].balance = balance;
                known[it.group] = true;
            }
        }
    }
    // A group with no entry of its own sits at the balance on its date (undated: after everything).
    let at = |d: Option<NaiveDate>| match d {
        Some(d) => prefix.iter().rev().find(|(x, _)| x.is_some_and(|x| x <= d)).map_or(Cents::ZERO, |(_, b)| *b),
        None => prefix.last().map_or(Cents::ZERO, |(_, b)| *b),
    };
    for (i, g) in groups.iter_mut().enumerate() {
        g.balance = match g.children.last() {
            Some(k) => k.balance,
            None if known[i] => g.balance,
            None => at(g.date),
        };
    }

    let mut pairs: Vec<(LedgerGroup, DateTime<Utc>)> = groups.into_iter().zip(created).collect();
    pairs.sort_by(|(a, ca), (b, cb)| newest(a.date, b.date).then(cb.cmp(ca)).then(a.id.cmp(&b.id)));
    let t = money::totals(&[], &lines, &income_amounts)?;
    Ok(Ledger { groups: pairs.into_iter().map(|(g, _)| g).collect(), summary: LedgerSummary { income: t.income, disbursed: t.paid, pending: t.pending, cash: t.cash } })
}

/// Date descending, undated last.
fn newest(a: Option<NaiveDate>, b: Option<NaiveDate>) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => y.cmp(&x),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

// ---- the audit trail (D-88) and restore (D-89) ----

/// `GET /financial/audit`: one project or all, one action or all, 50 a page, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AuditQuery {
    #[serde(default)]
    pub project: Option<Uuid>,
    #[serde(default)]
    pub action: Option<String>,
    /// The previous page's `next`.
    #[serde(default)]
    pub before: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditRow {
    pub id: Uuid,
    pub at: DateTime<Utc>,
    /// The person's name (BMP's own literal for an imported row).
    pub actor: Option<String>,
    pub project_id: Option<Uuid>,
    pub project: Option<String>,
    pub entity_type: String,
    pub entity_id: Option<Uuid>,
    /// A short name of the record, from its sealed copy.
    pub label: Option<String>,
    pub action: String,
    pub reason: Option<String>,
    /// A native delete of a project, BOQ item, purchase or income that is still gone, for an approver.
    pub restorable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditPage {
    pub rows: Vec<AuditRow>,
    pub next: Option<String>,
}

/// Undo of deletes, by audit event or by record id: exactly one of the two lists is filled. All or nothing.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RestoreRequest {
    #[serde(default)]
    pub events: Vec<Uuid>,
    #[serde(default)]
    pub records: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoredRow {
    pub entity_type: String,
    pub id: Uuid,
    /// The version after the restore, for a redo (a delete again).
    pub version: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreReply {
    pub restored: Vec<RestoredRow>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::financial::{Amount, ChargeRow};
    use crate::money::{totals, Stage};

    fn d(day: u32) -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(2026, 3, day)
    }

    fn at(n: i64) -> DateTime<Utc> {
        DateTime::<Utc>::UNIX_EPOCH + chrono::Duration::seconds(n)
    }

    fn amount(c: i64) -> Option<Amount> {
        Some(Cents(c).into())
    }

    /// A purchase with the given payments; `flag` is `full_includes_charges`.
    #[allow(clippy::too_many_arguments)]
    fn purchase(n: u128, actual: i64, down: i64, full: i64, flag: Option<bool>, charges: &[(i64, bool)], delivery: Option<u32>, created: i64) -> PurchaseRow {
        let mut r = PurchaseRow {
            id: Uuid::from_u128(n),
            origin: "native".into(),
            version: 1,
            project_id: Uuid::nil(),
            item_name: format!("Item {n}"),
            supplier: Some("Acme".into()),
            actual: amount(actual),
            discount: None,
            stage: Some(Stage::Paid),
            delivery_date: delivery.and_then(d),
            down: amount(down),
            down_date: None,
            full: amount(full),
            full_date: None,
            full_includes_charges: flag,
            boq_items: vec![],
            charges: charges
                .iter()
                .enumerate()
                .map(|(i, (a, paid))| ChargeRow { id: Uuid::from_u128(n * 100 + i as u128 + 1), origin: "native".into(), version: 1, date: None, description: format!("Charge {}", i + 1), amount: Cents(*a).into(), paid: Some(*paid) })
                .collect(),
            batches: vec![],
            effective: Cents::ZERO,
            paid: Cents::ZERO,
            balance: Cents::ZERO,
            overpaid: Cents::ZERO,
            batches_received: 0,
            batches_total: 0,
            next_stage: None,
            gate: None,
            created_at: at(created),
            files: vec![],
        };
        r.settle().unwrap();
        r
    }

    fn income(n: u128, cents: i64, date: Option<u32>, created: i64) -> IncomeRow {
        IncomeRow {
            id: Uuid::from_u128(1000 + n),
            origin: "native".into(),
            version: 1,
            project_id: Uuid::nil(),
            date: date.and_then(d),
            amount: amount(cents),
            source: Some("Client".into()),
            category: None,
            notes: None,
            files: vec![],
            created_at: at(created),
        }
    }

    fn cash_of(purchases: &[PurchaseRow], incomes: &[IncomeRow]) -> Cents {
        let lines: Vec<PurchaseLine> = purchases.iter().map(|p| PurchaseLine { id: p.id.to_string(), name: p.item_name.clone(), money: p.money() }).collect();
        totals(&[], &lines, &incomes.iter().map(|i| Cents(i.amount.as_ref().unwrap().cents)).collect::<Vec<_>>()).unwrap().cash
    }

    /// The newest group holds the last entry of the history, so its balance is the final one.
    fn final_balance(l: &Ledger) -> Cents {
        l.groups[0].balance
    }

    #[test]
    fn the_final_balance_equals_the_engines_cash_in_every_case() {
        let cases: Vec<(&str, Vec<PurchaseRow>)> = vec![
            ("flag true", vec![purchase(1, 100_000, 30_000, 70_000, Some(true), &[(10_000, true)], Some(20), 1)]),
            ("flag false", vec![purchase(1, 100_000, 30_000, 70_000, Some(false), &[(10_000, true)], Some(20), 1)]),
            ("H-14: price 100, a paid charge of 10, full 105", vec![purchase(1, 10_000, 0, 10_500, Some(true), &[(1_000, true)], Some(20), 1)]),
            ("a full payment smaller than its charges", vec![purchase(1, 10_000, 2_000, 500, Some(true), &[(1_000, true)], Some(20), 1)]),
            ("an unpaid charge and an unknown flag", vec![purchase(1, 10_000, 2_000, 8_000, None, &[(1_000, false), (500, true)], Some(20), 1)]),
        ];
        let incomes = [income(1, 500_000, Some(1), 1), income(2, 20_000, Some(5), 2)];
        for (name, ps) in cases {
            let l = ledger(&ps, &incomes).unwrap();
            assert_eq!(final_balance(&l), cash_of(&ps, &incomes), "{name}");
            assert_eq!(l.summary.cash, cash_of(&ps, &incomes), "{name}: the summary is the engine's");
            let g = l.groups.iter().find(|g| g.kind == LedgerGroupKind::Purchase).unwrap();
            let kids = Cents::sum(g.children.iter().map(|k| k.amount)).unwrap();
            assert_eq!(kids, g.paid, "{name}: the children add up to what was paid");
        }
    }

    #[test]
    fn a_short_full_payment_gets_one_adjustment_child() {
        let p = purchase(1, 10_000, 2_000, 500, Some(true), &[(1_000, true)], Some(20), 1);
        let l = ledger(&[p], &[]).unwrap();
        let kinds: Vec<_> = l.groups[0].children.iter().map(|k| k.kind).collect();
        assert!(kinds.contains(&LedgerChildKind::Adjustment) && kinds.contains(&LedgerChildKind::Charge));
        let adj = l.groups[0].children.iter().find(|k| k.kind == LedgerChildKind::Adjustment).unwrap();
        assert_eq!(adj.amount, Cents(-500), "paid 2,500 in all but the parts say 3,000");
        assert!(adj.id.ends_with("-adj"));
        let h14 = ledger(&[purchase(1, 10_000, 0, 10_500, Some(true), &[(1_000, true)], Some(20), 1)], &[]).unwrap();
        assert!(h14.groups[0].children.iter().all(|k| k.kind != LedgerChildKind::Adjustment), "the H-14 case needs none");
    }

    #[test]
    fn the_same_date_goes_income_first_then_creation_time_then_id() {
        let a = purchase(1, 10_000, 0, 4_000, Some(false), &[], Some(10), 5);
        let b = purchase(2, 10_000, 0, 3_000, Some(false), &[], Some(10), 3);
        let c = purchase(3, 10_000, 0, 2_000, Some(false), &[], Some(10), 3);
        let l = ledger(&[a, b, c], &[income(1, 100_000, Some(10), 9)]).unwrap();
        let g = |n: u128| l.groups.iter().find(|g| g.id == Uuid::from_u128(n)).unwrap();
        // Income first (+1,000.00), then b and c (created at 3; b has the smaller id), then a (created at 5).
        assert_eq!(l.groups.iter().find(|g| g.kind == LedgerGroupKind::Income).unwrap().balance, Cents(100_000));
        assert_eq!(g(2).balance, Cents(100_000 - 3_000));
        assert_eq!(g(3).balance, Cents(100_000 - 3_000 - 2_000));
        assert_eq!(g(1).balance, Cents(100_000 - 3_000 - 2_000 - 4_000));
    }

    #[test]
    fn undated_entries_come_last_and_a_payment_falls_back_to_the_delivery_date() {
        let dated = purchase(1, 10_000, 0, 1_000, Some(false), &[], Some(10), 1);
        let undated = purchase(2, 10_000, 0, 2_000, Some(false), &[], None, 1);
        let l = ledger(&[dated, undated], &[income(1, 50_000, Some(1), 1)]).unwrap();
        let g = |n: u128| l.groups.iter().find(|g| g.id == Uuid::from_u128(n)).unwrap();
        assert_eq!(g(1).children[0].date, d(10), "the full payment takes the delivery date");
        assert_eq!(g(1).balance, Cents(49_000));
        assert_eq!(g(2).children[0].date, None);
        assert_eq!(g(2).balance, Cents(47_000), "the undated payment is after every dated entry");
        assert_eq!(l.groups.last().unwrap().id, Uuid::from_u128(2), "undated groups are listed last");
    }

    #[test]
    fn a_parent_takes_its_last_childs_balance_and_one_without_payments_the_balance_at_its_date() {
        let paid = purchase(1, 10_000, 3_000, 0, Some(false), &[(500, true)], Some(5), 1);
        let none = purchase(2, 10_000, 0, 0, Some(false), &[], Some(7), 2);
        let l = ledger(&[paid, none], &[income(1, 100_000, Some(1), 1)]).unwrap();
        let g = |n: u128| l.groups.iter().find(|g| g.id == Uuid::from_u128(n)).unwrap();
        assert_eq!(g(1).children.len(), 2);
        assert_eq!(g(1).balance, g(1).children.last().unwrap().balance);
        assert_eq!(g(1).balance, Cents(100_000 - 3_000 - 500));
        assert!(g(2).children.is_empty());
        assert_eq!(g(2).balance, Cents(96_500), "the balance on day 7");
    }

    #[test]
    fn groups_are_newest_first_and_the_summary_is_the_engines() {
        let a = purchase(1, 10_000, 0, 1_000, Some(false), &[(500, false)], Some(2), 1);
        let b = purchase(2, 20_000, 5_000, 0, Some(false), &[], Some(9), 2);
        let incomes = [income(1, 70_000, Some(1), 1), income(2, 30_000, Some(9), 2)];
        let l = ledger(&[a.clone(), b.clone()], &incomes).unwrap();
        let dates: Vec<_> = l.groups.iter().map(|g| g.date).collect();
        assert_eq!(dates, vec![d(9), d(9), d(2), d(1)]);
        assert_eq!(l.groups[0].kind, LedgerGroupKind::Purchase, "a tie in date and creation time goes by id");
        let lines = [a, b].map(|p| PurchaseLine { id: p.id.to_string(), name: p.item_name.clone(), money: p.money() });
        let t = totals(&[], &lines, &[Cents(70_000), Cents(30_000)]).unwrap();
        assert_eq!((l.summary.income, l.summary.disbursed, l.summary.pending, l.summary.cash), (t.income, t.paid, t.pending, t.cash));
    }
}
