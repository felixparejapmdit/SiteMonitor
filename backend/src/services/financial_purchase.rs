//! The one write path for Financial purchases and their charges, batches and BOQ links
//! (Phase 15A; BMP-265, 684, 706, 716; D-80 to D-83).
//!
//! Same contract as `financial_write`: each function runs in the caller's transaction, checks its
//! permission first, validates with `shared`, locks the project row and then the purchase
//! (`FOR UPDATE`), checks the version, writes, and appends one audit row per purchase it changes.
//! Nothing here commits.

use std::collections::HashMap;

use sea_orm::ConnectionTrait;
use serde_json::{json, Value};
use uuid::Uuid;

use shared::financial::{
    self, Amount, BatchRow, BulkDeleteRequest, BulkStageRequest, ChargeRow, PurchaseBoard, PurchaseInput, PurchaseRow, PurchaseUpdate, StageRequest,
    ValidBatch, ValidCharge, ValidPurchase, VersionedId,
};
use shared::money::{auto_stage, duplicate_rule, stage_gate, Cents, DupKey, Stage};
use shared::Permission;

use crate::error::{AppError, AppResult};
use crate::services::financial_income;
use crate::services::financial_links as links;
use crate::services::financial_write::{amount_of, audit, count, project_state, reason, returning_id, stale, stmt, words, Entry};
use crate::state::CurrentUser;

const ORDER: &str = "ORDER BY p.delivery_date NULLS LAST, p.created_at, p.id";

fn too_large<E>(_: E) -> AppError {
    AppError::bad("These amounts are too large to add up.")
}

fn valid(input: &PurchaseInput) -> AppResult<ValidPurchase> {
    financial::validate_purchase(input).map_err(|e| AppError::bad(financial::field_words(&e)))
}

pub(crate) fn snap(row: &PurchaseRow) -> AppResult<Value> {
    serde_json::to_value(row).map_err(|e| AppError::Internal(e.into()))
}

/// The sealed copy of a purchase for the audit trail: the row the page sees, plus who made it, so a restore (D-89) can rebuild every column.
pub(crate) async fn sealed_copy(db: &impl ConnectionTrait, row: &PurchaseRow) -> AppResult<Value> {
    let mut copy = snap(row)?;
    let by = db.query_one(stmt("SELECT created_by FROM bmp_purchases WHERE id = $1", vec![row.id.into()])).await?.map(|r| r.try_get::<Option<Uuid>>("", "created_by")).transpose()?.flatten();
    copy["created_by"] = json!(by);
    Ok(copy)
}

// ---- reads: one query per table, not one per purchase (BMP-160-03) ----

/// Purchases matching `filter` (SQL over the alias `p`, one uuid parameter), in the board's order.
async fn rows(db: &impl ConnectionTrait, filter: &str, id: Uuid) -> AppResult<Vec<PurchaseRow>> {
    let scope = format!("SELECT p.id FROM bmp_purchases p WHERE {filter}");
    let mut links: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
    for r in db.query_all(stmt(&format!("SELECT purchase_id, boq_item_id FROM bmp_purchase_boq WHERE purchase_id IN ({scope}) ORDER BY ordinal"), vec![id.into()])).await? {
        links.entry(r.try_get("", "purchase_id")?).or_default().push(r.try_get("", "boq_item_id")?);
    }
    let mut charges: HashMap<Uuid, Vec<ChargeRow>> = HashMap::new();
    for r in db
        .query_all(stmt(
            &format!(
                "SELECT id, purchase_id, origin, version, charge_date, description, amount_cents, paid FROM bmp_charges \
                 WHERE purchase_id IN ({scope}) ORDER BY charge_date NULLS LAST, created_at, id"
            ),
            vec![id.into()],
        ))
        .await?
    {
        let amount = Amount::from(Cents(r.try_get("", "amount_cents")?));
        charges.entry(r.try_get("", "purchase_id")?).or_default().push(ChargeRow {
            id: r.try_get("", "id")?,
            origin: r.try_get("", "origin")?,
            version: r.try_get("", "version")?,
            date: r.try_get("", "charge_date")?,
            description: r.try_get("", "description")?,
            amount,
            paid: r.try_get("", "paid")?,
        });
    }
    let mut batches: HashMap<Uuid, Vec<BatchRow>> = HashMap::new();
    for r in db
        .query_all(stmt(
            &format!(
                "SELECT id, purchase_id, origin, version, quantity_e4, unit, delivery_date, received FROM bmp_batches \
                 WHERE purchase_id IN ({scope}) ORDER BY delivery_date NULLS LAST, created_at, id"
            ),
            vec![id.into()],
        ))
        .await?
    {
        batches.entry(r.try_get("", "purchase_id")?).or_default().push(BatchRow {
            id: r.try_get("", "id")?,
            origin: r.try_get("", "origin")?,
            version: r.try_get("", "version")?,
            quantity: shared::money::Qty(r.try_get("", "quantity_e4")?).format(),
            unit: r.try_get("", "unit")?,
            date: r.try_get("", "delivery_date")?,
            received: r.try_get("", "received")?,
        });
    }
    let mut files = financial_income::files(db, "purchase", &scope, id).await?;
    db.query_all(stmt(
        &format!(
            "SELECT p.id, p.origin, p.version, p.project_id, p.item_name, p.supplier, p.actual_cents, p.discount_cents, p.stage, p.delivery_date, \
             p.down_cents, p.down_date, p.full_cents, p.full_date, p.full_includes_charges, p.created_at FROM bmp_purchases p WHERE {filter} {ORDER}"
        ),
        vec![id.into()],
    ))
    .await?
    .iter()
    .map(|r| {
        let pid: Uuid = r.try_get("", "id")?;
        let mut row = PurchaseRow {
            id: pid,
            origin: r.try_get("", "origin")?,
            version: r.try_get("", "version")?,
            project_id: r.try_get("", "project_id")?,
            item_name: r.try_get("", "item_name")?,
            supplier: r.try_get("", "supplier")?,
            actual: amount_of(r, "actual_cents")?,
            discount: amount_of(r, "discount_cents")?,
            stage: r.try_get::<Option<String>>("", "stage")?.as_deref().and_then(Stage::parse),
            delivery_date: r.try_get("", "delivery_date")?,
            down: amount_of(r, "down_cents")?,
            down_date: r.try_get("", "down_date")?,
            full: amount_of(r, "full_cents")?,
            full_date: r.try_get("", "full_date")?,
            full_includes_charges: r.try_get("", "full_includes_charges")?,
            boq_items: links.remove(&pid).unwrap_or_default(),
            charges: charges.remove(&pid).unwrap_or_default(),
            batches: batches.remove(&pid).unwrap_or_default(),
            effective: Cents::ZERO,
            paid: Cents::ZERO,
            balance: Cents::ZERO,
            overpaid: Cents::ZERO,
            batches_received: 0,
            batches_total: 0,
            next_stage: None,
            gate: None,
            created_at: r.try_get("", "created_at")?,
            files: files.remove(&pid).unwrap_or_default(),
        };
        row.settle().map_err(too_large)?;
        Ok(row)
    })
    .collect()
}

/// A project's purchases in order, with the procurement summary the engine works out from them.
pub async fn purchase_board(db: &impl ConnectionTrait, project: Uuid) -> AppResult<PurchaseBoard> {
    let purchases = rows(db, "p.project_id = $1", project).await?;
    let summary = financial::summarize(&purchases).map_err(too_large)?;
    Ok(PurchaseBoard { purchases, summary })
}

pub async fn purchase_row(db: &impl ConnectionTrait, id: Uuid) -> AppResult<PurchaseRow> {
    rows(db, "p.id = $1", id).await?.pop().ok_or_else(|| AppError::not_found("purchase"))
}

pub async fn project_of_purchase(db: &impl ConnectionTrait, id: Uuid) -> AppResult<Uuid> {
    let r = db.query_one(stmt("SELECT project_id FROM bmp_purchases WHERE id = $1", vec![id.into()])).await?.ok_or_else(|| AppError::not_found("purchase"))?;
    Ok(r.try_get("", "project_id")?)
}

// ---- locks and shared rules ----

/// Locks the purchase's project first, then the purchase: the order every purchase write uses.
async fn lock(db: &impl ConnectionTrait, id: Uuid) -> AppResult<PurchaseRow> {
    project_state(db, project_of_purchase(db, id).await?).await?;
    db.query_one(stmt("SELECT id FROM bmp_purchases WHERE id = $1 FOR UPDATE", vec![id.into()])).await?.ok_or_else(|| AppError::not_found("purchase"))?;
    purchase_row(db, id).await
}

/// The review queue decides first (D-80): an unsettled owner question is not for a form to answer.
async fn refuse_open_review(db: &impl ConnectionTrait, id: Uuid) -> AppResult<()> {
    let open = count(
        db,
        "SELECT count(*) AS n FROM bmp_review_items r JOIN bmp_purchases p ON p.source_id = r.source_key \
         WHERE p.id = $1 AND r.collection = 'purchases' AND r.status = 'Open' AND r.kind IN ('AmbiguousFullPayment', 'MissingFlag')",
        id,
    )
    .await?;
    if open > 0 {
        return Err(AppError::Conflict("This purchase has an open review item: an approver settles it in the review list first.".into()));
    }
    Ok(())
}

async fn check_links(db: &impl ConnectionTrait, project: Uuid, items: &[Uuid]) -> AppResult<()> {
    for item in items {
        let found = db.query_one(stmt("SELECT 1 AS found FROM bmp_boq_items WHERE id = $1 AND project_id = $2", vec![(*item).into(), project.into()])).await?;
        if found.is_none() {
            return Err(AppError::bad("Link BOQ items from this project only."));
        }
    }
    Ok(())
}

/// The stage a save lands on (D-81): it advances by itself, never backwards unless an approver says why,
/// and must pass the gate with the price including charges. `pay` is (down, full, effective price).
fn land(me: &CurrentUser, wanted: Stage, stored: Option<Stage>, why: &str, pay: (Cents, Cents, Cents), received: &[bool]) -> AppResult<(Stage, Option<Value>)> {
    let stage = auto_stage(wanted, pay.0, received);
    let mut sealed = None;
    if let Some(stored) = stored.filter(|s| wanted.rank() < s.rank()) {
        if !me.0.can(Permission::ApproveFinancial) {
            return Err(AppError::forbidden("Moving back a stage needs Approve Financial decisions."));
        }
        if why.trim().is_empty() {
            return Err(AppError::bad("Say why this purchase moves back a stage."));
        }
        if stage.rank() >= stored.rank() {
            return Err(AppError::bad(if stage == Stage::Delivered {
                "Every batch is received, so it stays Delivered: untick a batch first."
            } else {
                "A down payment is recorded, so it stays Deposit: clear it first."
            }));
        }
        sealed = Some(reason(why)?);
    }
    if let Some(blocked) = stage_gate(stage, pay.2, pay.0, pay.1) {
        return Err(AppError::bad(blocked));
    }
    Ok((stage, sealed))
}

fn land_form(me: &CurrentUser, v: &ValidPurchase, stored: Option<Stage>, why: &str) -> AppResult<(Stage, Option<Value>)> {
    let received: Vec<bool> = v.batches.iter().map(|b| b.received).collect();
    land(me, v.stage, stored, why, (v.down, v.full, v.money().effective_price().map_err(too_large)?), &received)
}

fn land_row(me: &CurrentUser, r: &PurchaseRow, wanted: Stage, why: &str) -> AppResult<(Stage, Option<Value>)> {
    let cents = |a: &Option<Amount>| Cents(a.as_ref().map_or(0, |a| a.cents));
    let received: Vec<bool> = r.batches.iter().map(|b| b.received == Some(true)).collect();
    land(me, wanted, r.stage, why, (cents(&r.down), cents(&r.full), r.effective), &received)
}

/// A refusal or a conflict becomes the words naming the purchase; anything else is not for the person.
fn soft(e: AppError) -> AppResult<String> {
    match e {
        AppError::BadRequest(m) | AppError::Conflict(m) | AppError::Forbidden(m) => Ok(m),
        e => Err(e),
    }
}

/// A bulk refusal naming up to five purchases (D-81, D-83).
fn refusal(head: &str, fails: &[String]) -> String {
    let list = fails.iter().take(5).map(|f| f.trim_end_matches('.')).collect::<Vec<_>>().join("; ");
    let more = fails.len().saturating_sub(5);
    format!("Nothing was changed. {head} {list}{}.", if more > 0 { format!(" (and {more} more)") } else { String::new() })
}

fn sorted(items: &[VersionedId]) -> AppResult<Vec<VersionedId>> {
    if items.is_empty() {
        return Err(AppError::bad("Pick at least one purchase."));
    }
    let mut items = items.to_vec();
    items.sort_by_key(|i| i.id);
    items.dedup_by_key(|i| i.id);
    Ok(items)
}

// ---- writes ----

async fn add_charge(db: &impl ConnectionTrait, me: &CurrentUser, project: Uuid, purchase: Uuid, c: &ValidCharge) -> AppResult<()> {
    db.execute(stmt(
        "INSERT INTO bmp_charges (origin, purchase_id, project_id, charge_date, description, amount_cents, paid, created_by) VALUES ('native', $1, $2, $3, $4, $5, $6, $7)",
        vec![purchase.into(), project.into(), c.date.into(), c.description.clone().into(), c.amount.0.into(), c.paid.into(), me.0.id.into()],
    ))
    .await?;
    Ok(())
}

async fn add_batch(db: &impl ConnectionTrait, me: &CurrentUser, project: Uuid, purchase: Uuid, b: &ValidBatch) -> AppResult<()> {
    let unit = (!b.unit.is_empty()).then(|| b.unit.clone());
    db.execute(stmt(
        "INSERT INTO bmp_batches (origin, purchase_id, project_id, quantity_e4, unit, delivery_date, received, created_by) VALUES ('native', $1, $2, $3, $4, $5, $6, $7)",
        vec![purchase.into(), project.into(), b.quantity.0.into(), unit.into(), b.date.into(), b.received.into(), me.0.id.into()],
    ))
    .await?;
    Ok(())
}

async fn add_links(db: &impl ConnectionTrait, project: Uuid, purchase: Uuid, items: &[Uuid]) -> AppResult<()> {
    for (n, item) in items.iter().enumerate() {
        db.execute(stmt(
            "INSERT INTO bmp_purchase_boq (purchase_id, boq_item_id, project_id, ordinal) VALUES ($1, $2, $3, $4)",
            vec![purchase.into(), (*item).into(), project.into(), (n as i32).into()],
        ))
        .await?;
    }
    Ok(())
}

/// Inserts a native purchase with its links, charges and batches.
async fn insert(db: &impl ConnectionTrait, me: &CurrentUser, project: Uuid, v: &ValidPurchase) -> AppResult<Uuid> {
    let id = returning_id(
        db,
        "INSERT INTO bmp_purchases (origin, project_id, item_name, supplier, actual_cents, discount_cents, stage, delivery_date, down_cents, down_date, full_cents, full_date, \
         full_includes_charges, created_by) VALUES ('native', $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13) RETURNING id",
        vec![
            project.into(),
            v.item_name.clone().into(),
            v.supplier.clone().into(),
            v.actual.0.into(),
            v.discount.0.into(),
            v.stage.as_str().into(),
            v.delivery_date.into(),
            v.down.0.into(),
            v.down_date.into(),
            v.full.0.into(),
            v.full_date.into(),
            v.full_includes_charges.into(),
            me.0.id.into(),
        ],
    )
    .await?;
    add_links(db, project, id, &v.boq_items).await?;
    for c in &v.charges {
        add_charge(db, me, project, id, c).await?;
    }
    for b in &v.batches {
        add_batch(db, me, project, id, b).await?;
    }
    Ok(id)
}

async fn audit_created(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, copied_from: Option<Uuid>) -> AppResult<()> {
    let row = purchase_row(db, id).await?;
    let mut after = snap(&row)?;
    if let Some(src) = copied_from {
        after["duplicated_from"] = json!(src);
    }
    audit(db, me, Entry { entity: "purchase", id, project: row.project_id, action: "CREATE", before: None, after: Some(after), reason: None }).await
}

async fn audit_updated(db: &impl ConnectionTrait, me: &CurrentUser, before: &PurchaseRow, why: Option<Value>) -> AppResult<()> {
    let after = purchase_row(db, before.id).await?;
    audit(db, me, Entry { entity: "purchase", id: before.id, project: before.project_id, action: "UPDATE", before: Some(snap(before)?), after: Some(snap(&after)?), reason: why }).await
}

/// The purchases already in the project that this one looks like (D-82), as a 409 in words.
async fn warn_duplicates(db: &impl ConnectionTrait, project: Uuid, v: &ValidPurchase) -> AppResult<()> {
    let new = DupKey { item: v.item_name.clone(), supplier: v.supplier.clone(), delivery_date: Some(v.delivery_date), net: v.net() };
    let mut hits = vec![];
    for r in db
        .query_all(stmt("SELECT item_name, supplier, delivery_date, actual_cents, discount_cents FROM bmp_purchases WHERE project_id = $1 ORDER BY delivery_date, created_at, id", vec![project.into()]))
        .await?
    {
        let Some(actual) = r.try_get::<Option<i64>>("", "actual_cents")? else { continue };
        let old = DupKey {
            item: r.try_get("", "item_name")?,
            supplier: r.try_get::<Option<String>>("", "supplier")?.unwrap_or_default(),
            delivery_date: r.try_get("", "delivery_date")?,
            net: Cents(actual.saturating_sub(r.try_get::<Option<i64>>("", "discount_cents")?.unwrap_or(0))),
        };
        if duplicate_rule(&new, &old).is_some() {
            hits.push(format!("{} from {} ({})", old.item, old.supplier, old.net.format()));
        }
    }
    if hits.is_empty() {
        return Ok(());
    }
    let more = hits.len().saturating_sub(3);
    let shown = hits.iter().take(3).cloned().collect::<Vec<_>>().join("; ");
    Err(AppError::Conflict(format!(
        "This looks like a purchase already in this project: {shown}{}. Confirm to save it anyway.",
        if more > 0 { format!(" and {more} more") } else { String::new() }
    )))
}

/// Creates a native purchase (D-80, D-82) and returns its id.
pub async fn create_purchase(db: &impl ConnectionTrait, me: &CurrentUser, project: Uuid, input: &PurchaseInput) -> AppResult<Uuid> {
    me.require(Permission::EditFinancial)?;
    let mut v = valid(input)?;
    project_state(db, project).await?;
    check_links(db, project, &v.boq_items).await?;
    // The gate first: "Save anyway" on a duplicate must not lead to a refusal the person wasn't shown.
    v.stage = land_form(me, &v, None, "")?.0;
    if !input.duplicate_ok {
        warn_duplicates(db, project, &v).await?;
    }
    let id = insert(db, me, project, &v).await?;
    audit_created(db, me, id, None).await?;
    Ok(id)
}

/// An imported charge or batch may be changed but not removed (D-83), and every child named must be this purchase's.
fn check_children(before: &PurchaseRow, v: &ValidPurchase) -> AppResult<()> {
    let foreign = |what: &str| AppError::bad(format!("A {what} on this form isn't on this purchase."));
    let kept = |what: &str| AppError::Conflict(format!("This {what} was imported from a BMP backup, so it can't be removed. Change it instead."));
    if v.charges.iter().filter_map(|c| c.id).any(|id| before.charges.iter().all(|o| o.id != id)) {
        return Err(foreign("charge"));
    }
    if v.batches.iter().filter_map(|b| b.id).any(|id| before.batches.iter().all(|o| o.id != id)) {
        return Err(foreign("batch"));
    }
    if before.charges.iter().any(|o| o.origin != "native" && v.charges.iter().all(|c| c.id != Some(o.id))) {
        return Err(kept("charge"));
    }
    if before.batches.iter().any(|o| o.origin != "native" && v.batches.iter().all(|b| b.id != Some(o.id))) {
        return Err(kept("batch"));
    }
    Ok(())
}

/// Brings the links, charges and batches to the form: gone ones deleted, new ones inserted, changed ones versioned.
async fn sync_children(db: &impl ConnectionTrait, me: &CurrentUser, before: &PurchaseRow, v: &ValidPurchase) -> AppResult<()> {
    let (id, project) = (before.id, before.project_id);
    db.execute(stmt("DELETE FROM bmp_purchase_boq WHERE purchase_id = $1", vec![id.into()])).await?;
    add_links(db, project, id, &v.boq_items).await?;
    for o in before.charges.iter().filter(|o| v.charges.iter().all(|c| c.id != Some(o.id))) {
        db.execute(stmt("DELETE FROM bmp_charges WHERE id = $1", vec![o.id.into()])).await?;
    }
    for c in &v.charges {
        match before.charges.iter().find(|o| Some(o.id) == c.id) {
            None => add_charge(db, me, project, id, c).await?,
            Some(o) if (o.date, &o.description, o.amount.cents, o.paid) != (c.date, &c.description, c.amount.0, Some(c.paid)) => {
                db.execute(stmt(
                    "UPDATE bmp_charges SET charge_date = $2, description = $3, amount_cents = $4, paid = $5, version = version + 1, updated_at = now() WHERE id = $1",
                    vec![o.id.into(), c.date.into(), c.description.clone().into(), c.amount.0.into(), c.paid.into()],
                ))
                .await?;
            }
            Some(_) => {}
        }
    }
    for o in before.batches.iter().filter(|o| v.batches.iter().all(|b| b.id != Some(o.id))) {
        db.execute(stmt("DELETE FROM bmp_batches WHERE id = $1", vec![o.id.into()])).await?;
    }
    for b in &v.batches {
        match before.batches.iter().find(|o| Some(o.id) == b.id) {
            None => add_batch(db, me, project, id, b).await?,
            Some(o) if (o.quantity.as_str(), o.unit.as_deref().unwrap_or(""), o.date, o.received) != (b.quantity.format().as_str(), b.unit.as_str(), b.date, Some(b.received)) => {
                let unit = (!b.unit.is_empty()).then(|| b.unit.clone());
                db.execute(stmt(
                    "UPDATE bmp_batches SET quantity_e4 = $2, unit = $3, delivery_date = $4, received = $5, version = version + 1, updated_at = now() WHERE id = $1",
                    vec![o.id.into(), b.quantity.0.into(), unit.into(), b.date.into(), b.received.into()],
                ))
                .await?;
            }
            Some(_) => {}
        }
    }
    Ok(())
}

/// Edits a purchase and its children in one request. An imported record keeps its origin and source id,
/// so a re-import leaves the edit alone; its first edit must meet the rule (D-78, D-80).
pub async fn edit_purchase(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, u: &PurchaseUpdate) -> AppResult<()> {
    me.require(Permission::EditFinancial)?;
    let mut v = valid(&u.purchase)?;
    let before = lock(db, id).await?;
    stale(u.version, before.version)?;
    refuse_open_review(db, id).await?;
    check_links(db, before.project_id, &v.boq_items).await?;
    check_children(&before, &v)?;
    let (stage, why) = land_form(me, &v, before.stage, &u.reason)?;
    v.stage = stage;
    db.execute(stmt(
        "UPDATE bmp_purchases SET item_name = $2, supplier = $3, actual_cents = $4, discount_cents = $5, stage = $6, delivery_date = $7, down_cents = $8, down_date = $9, \
         full_cents = $10, full_date = $11, full_includes_charges = $12, version = version + 1, updated_at = now() WHERE id = $1",
        vec![
            id.into(),
            v.item_name.clone().into(),
            v.supplier.clone().into(),
            v.actual.0.into(),
            v.discount.0.into(),
            v.stage.as_str().into(),
            v.delivery_date.into(),
            v.down.0.into(),
            v.down_date.into(),
            v.full.0.into(),
            v.full_date.into(),
            v.full_includes_charges.into(),
        ],
    ))
    .await?;
    sync_children(db, me, &before, &v).await?;
    audit_updated(db, me, &before, why).await
}

async fn write_stage(db: &impl ConnectionTrait, me: &CurrentUser, before: &PurchaseRow, stage: Stage, why: Option<Value>) -> AppResult<()> {
    db.execute(stmt("UPDATE bmp_purchases SET stage = $2, version = version + 1, updated_at = now() WHERE id = $1", vec![before.id.into(), stage.as_str().into()])).await?;
    audit_updated(db, me, before, why).await
}

/// Moves one purchase to a stage. Forward needs Edit; back needs Approve and a reason (D-81).
/// The same stage is no write and no audit row.
pub async fn set_stage(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, req: &StageRequest) -> AppResult<()> {
    me.require(Permission::EditFinancial)?;
    let before = lock(db, id).await?;
    stale(req.version, before.version)?;
    refuse_open_review(db, id).await?;
    if before.stage == Some(req.stage) {
        return Ok(());
    }
    let (stage, why) = land_row(me, &before, req.stage, &req.reason)?;
    if before.stage == Some(stage) {
        return Ok(());
    }
    write_stage(db, me, &before, stage, why).await
}

/// One purchase's part of a bulk move: `None` when it is already at or past the stage (BMP-928-H03).
async fn plan_move(db: &impl ConnectionTrait, me: &CurrentUser, item: &VersionedId, before: &PurchaseRow, wanted: Stage) -> AppResult<Option<Stage>> {
    if before.stage.is_some_and(|s| s.rank() >= wanted.rank()) {
        return Ok(None);
    }
    stale(item.version, before.version)?;
    refuse_open_review(db, before.id).await?;
    Ok(Some(land_row(me, before, wanted, "")?.0))
}

/// Moves purchases forward to a stage, all or nothing (D-81). The stage must be later than each one's own,
/// those already there or past are left alone, and every gate and open review item still applies.
pub async fn bulk_stage(db: &impl ConnectionTrait, me: &CurrentUser, project: Uuid, req: &BulkStageRequest) -> AppResult<()> {
    me.require(Permission::EditFinancial)?;
    let items = sorted(&req.items)?;
    project_state(db, project).await?;
    let (mut moves, mut fails, mut conflict) = (vec![], vec![], false);
    for item in &items {
        // Checked before the lock, so a stray id never locks another project.
        if project_of_purchase(db, item.id).await? != project {
            return Err(AppError::bad("A selected purchase isn't in this project."));
        }
        let before = lock(db, item.id).await?;
        match plan_move(db, me, item, &before, req.stage).await {
            Ok(Some(stage)) => moves.push((before, stage)),
            Ok(None) => {}
            Err(e) => {
                conflict |= matches!(e, AppError::Conflict(_));
                let why = soft(e)?;
                fails.push(format!("{}: {why}", before.item_name));
            }
        }
    }
    if !fails.is_empty() {
        let msg = refusal(&format!("{} can't move to {}:", words(fails.len() as i64, "purchase", "purchases"), req.stage.as_str()), &fails);
        return Err(if conflict { AppError::Conflict(msg) } else { AppError::bad(msg) });
    }
    for (before, stage) in &moves {
        write_stage(db, me, before, *stage, None).await?;
    }
    Ok(())
}

/// Copies a purchase at Quote with no payments, its charges unpaid and its batches not received (D-83).
/// The copy goes through the same rule and skips the duplicate warning.
pub async fn duplicate_purchase(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid) -> AppResult<Uuid> {
    me.require(Permission::EditFinancial)?;
    let src = lock(db, id).await?;
    let mut input = src.input();
    input.item_name = format!("{} (copy)", src.item_name);
    input.stage = Stage::Quote;
    (input.down, input.down_date, input.full, input.full_date, input.full_includes_charges) = (String::new(), None, String::new(), None, false);
    for c in &mut input.charges {
        (c.id, c.paid) = (None, false);
    }
    for b in &mut input.batches {
        (b.id, b.received) = (None, false);
    }
    let mut v = valid(&input)?;
    check_links(db, src.project_id, &v.boq_items).await?;
    v.stage = land_form(me, &v, None, "")?.0;
    let copy = insert(db, me, src.project_id, &v).await?;
    audit_created(db, me, copy, Some(id)).await?;
    Ok(copy)
}

async fn can_delete(db: &impl ConnectionTrait, item: &VersionedId, before: &PurchaseRow) -> AppResult<()> {
    stale(item.version, before.version)?;
    if before.origin != "native" {
        return Err(AppError::Conflict("This purchase was imported from a BMP backup, so it can't be deleted.".into()));
    }
    let files = count(db, "SELECT count(*) AS n FROM bmp_attachments WHERE owner_id = $1", before.id).await?;
    if files > 0 {
        return Err(AppError::Conflict(format!("It has {} attached, so it can't be deleted.", words(files, "file", "files"))));
    }
    Ok(())
}

/// Deletes native purchases with their charges, batches and links, all or nothing (D-83). Each one's
/// audit row keeps a sealed copy of everything it held, for the undo of Phase 16.
pub async fn delete_purchases(db: &impl ConnectionTrait, me: &CurrentUser, project: Uuid, req: &BulkDeleteRequest) -> AppResult<()> {
    me.require(Permission::ApproveFinancial)?;
    let why = reason(&req.reason)?;
    let items = sorted(&req.items)?;
    project_state(db, project).await?;
    let (mut doomed, mut fails) = (vec![], vec![]);
    for item in &items {
        // Checked before the lock, so a stray id never locks another project.
        if project_of_purchase(db, item.id).await? != project {
            return Err(AppError::bad("A selected purchase isn't in this project."));
        }
        let before = lock(db, item.id).await?;
        // Refuses the whole request, naming the purchase, before anything is deleted.
        if links::replacements_of(db, before.id).await? > 0 {
            return Err(AppError::Conflict(links::purchase_linked(&before.item_name)));
        }
        match can_delete(db, item, &before).await {
            Ok(()) => doomed.push(before),
            Err(e) => fails.push(format!("{}: {}", before.item_name, soft(e)?)),
        }
    }
    if !fails.is_empty() {
        return Err(AppError::Conflict(refusal(&format!("{} can't be deleted:", words(fails.len() as i64, "purchase", "purchases")), &fails)));
    }
    for before in doomed {
        // A link made between the check and the delete is the same refusal, never a 500.
        db.execute(stmt("DELETE FROM bmp_purchases WHERE id = $1", vec![before.id.into()])).await.map_err(|e| links::if_linked(e, links::purchase_linked(&before.item_name)))?;
        audit(db, me, Entry { entity: "purchase", id: before.id, project, action: "DELETE", before: Some(sealed_copy(db, &before).await?), after: None, reason: Some(why.clone()) }).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::financial_write::tests::{audits, item, project, start, who};
    use crate::services::financial_write::{create_project, insert_boq};
    use crate::services::vault;
    use chrono::NaiveDate;
    use sea_orm::{DatabaseConnection, DatabaseTransaction};
    use shared::financial::{BatchInput, ChargeInput};
    use shared::UserRole;

    struct Fx {
        _db: DatabaseConnection,
        txn: DatabaseTransaction,
        editor: CurrentUser,
        approver: CurrentUser,
        project: Uuid,
    }

    /// An open transaction on an emptied BMP schema with a project, or `None` without the test database or an account.
    async fn setup() -> Option<Fx> {
        let db = crate::testdb::connect().await?;
        let (txn, actor) = start(&db).await;
        let actor = actor?;
        let editor = who(UserRole::OfficeAdmin, &[Permission::ViewFinancial, Permission::EditFinancial], actor);
        let approver = who(UserRole::OfficeAdmin, &[Permission::ViewFinancial, Permission::EditFinancial, Permission::ApproveFinancial], actor);
        let project = create_project(&txn, &editor, &project("Tower")).await.unwrap();
        Some(Fx { _db: db, txn, editor, approver, project })
    }

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 3, d).unwrap()
    }

    /// A valid Quote on day 1. It skips the duplicate warning unless a test turns that on.
    fn form(name: &str, actual: &str) -> PurchaseInput {
        PurchaseInput {
            item_name: name.into(),
            supplier: "Acme".into(),
            actual: actual.into(),
            discount: String::new(),
            stage: Stage::Quote,
            delivery_date: Some(day(1)),
            down: String::new(),
            down_date: None,
            full: String::new(),
            full_date: None,
            full_includes_charges: false,
            boq_items: vec![],
            charges: vec![],
            batches: vec![],
            duplicate_ok: true,
        }
    }

    fn charge(description: &str, amount: &str, paid: bool) -> ChargeInput {
        ChargeInput { id: None, date: None, description: description.into(), amount: amount.into(), paid }
    }

    fn batch(quantity: &str, received: bool) -> BatchInput {
        BatchInput { id: None, quantity: quantity.into(), unit: String::new(), date: None, received }
    }

    fn update(version: i32, purchase: PurchaseInput) -> PurchaseUpdate {
        PurchaseUpdate { version, purchase, reason: String::new() }
    }

    async fn make(fx: &Fx, input: PurchaseInput) -> Uuid {
        create_purchase(&fx.txn, &fx.editor, fx.project, &input).await.unwrap()
    }

    async fn stage_of(fx: &Fx, id: Uuid) -> Option<Stage> {
        purchase_row(&fx.txn, id).await.unwrap().stage
    }

    async fn at_version(fx: &Fx, id: Uuid) -> VersionedId {
        VersionedId { id, version: purchase_row(&fx.txn, id).await.unwrap().version }
    }

    async fn all_at_version(fx: &Fx, ids: &[Uuid]) -> Vec<VersionedId> {
        let mut v = vec![];
        for id in ids {
            v.push(at_version(fx, *id).await);
        }
        v
    }

    /// An imported purchase (stage as given, none when `None`) with one imported charge.
    async fn imported(fx: &Fx, stage: Option<&str>) -> Uuid {
        let id = returning_id(
            &fx.txn,
            "INSERT INTO bmp_purchases (source_id, origin, project_id, item_name, supplier, actual_cents, discount_cents, stage, delivery_date) \
             VALUES ('imp-1', 'import', $1, 'Imported', 'Old Co', 100000, 0, $2, '2026-03-01') RETURNING id",
            vec![fx.project.into(), stage.map(str::to_string).into()],
        )
        .await
        .unwrap();
        fx.txn
            .execute(stmt("INSERT INTO bmp_charges (source_id, origin, purchase_id, project_id, description, amount_cents) VALUES ('c-1', 'import', $1, $2, 'Hauling', 5000)", vec![id.into(), fx.project.into()]))
            .await
            .unwrap();
        id
    }

    async fn rows_of(fx: &Fx, table: &str) -> i64 {
        count(&fx.txn, &format!("SELECT count(*) AS n FROM {table} WHERE project_id = $1"), fx.project).await.unwrap()
    }

    #[tokio::test]
    async fn the_lifecycle_children_and_links() {
        let Some(fx) = setup().await else { return };
        let other = create_project(&fx.txn, &fx.editor, &project("Other")).await.unwrap();
        let foreign = insert_boq(&fx.txn, &fx.editor, other, None, &item("Rebar", "1", "1")).await.unwrap();
        let own = insert_boq(&fx.txn, &fx.editor, fx.project, None, &item("Cement", "1", "1")).await.unwrap();

        let mut input = form("Cement", "1000");
        input.boq_items = vec![foreign];
        assert!(matches!(create_purchase(&fx.txn, &fx.editor, fx.project, &input).await, Err(AppError::BadRequest(_))), "another project's BOQ item is refused");
        input.boq_items = vec![own];
        input.charges = vec![charge("Hauling", "100", true), charge("Fee", "50", false)];
        input.batches = vec![batch("10", false), batch("5", false)];
        let before = audits(&fx.txn, "CREATE").await;
        let id = make(&fx, input).await;
        assert_eq!(audits(&fx.txn, "CREATE").await, before + 1, "one audit row for the purchase and its children");
        let row = purchase_row(&fx.txn, id).await.unwrap();
        assert_eq!((row.version, row.origin.as_str(), row.boq_items.clone(), row.charges.len(), row.batches.len(), row.effective), (1, "native", vec![own], 2, 2, Cents(115_000)));

        assert!(matches!(edit_purchase(&fx.txn, &fx.editor, id, &update(9, row.input())).await, Err(AppError::Conflict(_))), "a stale version is a 409");
        let mut foreign_child = row.input();
        foreign_child.charges[0].id = Some(Uuid::new_v4());
        assert!(matches!(edit_purchase(&fx.txn, &fx.editor, id, &update(1, foreign_child)).await, Err(AppError::BadRequest(_))), "a child that isn't this purchase's");

        let mut e = row.input();
        e.charges.retain(|c| c.description != "Fee");
        e.charges.iter_mut().find(|c| c.description == "Hauling").unwrap().amount = "120".into();
        e.charges.push(charge("Tip", "10", true));
        e.batches.iter_mut().find(|b| b.quantity == "10").unwrap().received = true;
        edit_purchase(&fx.txn, &fx.editor, id, &update(1, e)).await.unwrap();
        let row = purchase_row(&fx.txn, id).await.unwrap();
        let by = |d: &str| row.charges.iter().find(|c| c.description == d).unwrap().version;
        assert_eq!((row.version, row.charges.len(), by("Hauling"), by("Tip")), (2, 2, 2, 1), "removed, changed and added; only the changed one moves its version");
        let batches: std::collections::BTreeMap<&str, i32> = row.batches.iter().map(|b| (b.quantity.as_str(), b.version)).collect();
        assert_eq!(batches, std::collections::BTreeMap::from([("10", 2), ("5", 1)]));
        assert_eq!(audits(&fx.txn, "UPDATE").await, 1);

        let imp = imported(&fx, Some("quote")).await;
        let irow = purchase_row(&fx.txn, imp).await.unwrap();
        let mut gone = irow.input();
        gone.charges.clear();
        assert!(matches!(edit_purchase(&fx.txn, &fx.editor, imp, &update(1, gone)).await, Err(AppError::Conflict(m)) if m.contains("imported")), "an imported charge can't be removed");
        let mut changed = irow.input();
        changed.charges[0].amount = "60".into();
        edit_purchase(&fx.txn, &fx.editor, imp, &update(1, changed)).await.unwrap();
        let irow = purchase_row(&fx.txn, imp).await.unwrap();
        assert_eq!((irow.charges[0].origin.as_str(), irow.charges[0].version, irow.charges[0].amount.cents, irow.origin.as_str()), ("import", 2, 6_000, "import"), "changed, still imported");
    }

    #[tokio::test]
    async fn an_imported_purchase_with_no_stage_takes_its_stated_stage_as_forward() {
        let Some(fx) = setup().await else { return };
        let imp = imported(&fx, None).await;
        let row = purchase_row(&fx.txn, imp).await.unwrap();
        assert_eq!((row.stage, row.next_stage), (None, None));
        let mut e = row.input();
        e.stage = Stage::Deposit;
        e.down = "100".into();
        edit_purchase(&fx.txn, &fx.editor, imp, &update(1, e)).await.unwrap();
        assert_eq!(stage_of(&fx, imp).await, Some(Stage::Deposit), "no approver was needed");
    }

    #[tokio::test]
    async fn the_gate_of_the_stage_it_lands_on_always_applies() {
        let Some(fx) = setup().await else { return };
        let f = &fx;
        let create = |i: PurchaseInput| async move { create_purchase(&f.txn, &f.editor, f.project, &i).await };
        assert!(matches!(create(PurchaseInput { stage: Stage::Paid, ..form("A", "1000") }).await, Err(AppError::BadRequest(m)) if m.contains("Record a payment")), "Paid with no payment");
        assert!(matches!(create(PurchaseInput { stage: Stage::Deposit, ..form("A", "1000") }).await, Err(AppError::BadRequest(m)) if m.contains("down payment")), "Deposit with no down payment");
        create(PurchaseInput { stage: Stage::Paid, full: "1000".into(), ..form("A", "1000") }).await.unwrap();
        let unpaid_charge = PurchaseInput { stage: Stage::Paid, down: "1000".into(), charges: vec![charge("Fee", "200", false)], ..form("B", "1000") };
        assert!(matches!(create(unpaid_charge).await, Err(AppError::BadRequest(m)) if m.contains("remaining payment")), "the paid gate sees the charges (H-02)");
        assert_eq!(rows_of(&fx, "bmp_purchases").await, 1, "a refusal wrote nothing");
        let id = create(PurchaseInput { stage: Stage::Paid, full: "1500".into(), ..form("C", "1000") }).await.unwrap();
        assert_eq!(purchase_row(&fx.txn, id).await.unwrap().overpaid, Cents(50_000), "paying more is shown, not refused");
    }

    #[tokio::test]
    async fn a_save_advances_the_stage_by_itself_and_never_back() {
        let Some(fx) = setup().await else { return };
        let a = make(&fx, PurchaseInput { down: "100".into(), ..form("A", "1000") }).await;
        assert_eq!(stage_of(&fx, a).await, Some(Stage::Deposit), "a down payment on a quote");
        let b = make(&fx, PurchaseInput { batches: vec![batch("1", true), batch("2", true)], ..form("B", "1000") }).await;
        assert_eq!(stage_of(&fx, b).await, Some(Stage::Delivered), "every batch received");
        let c = make(&fx, PurchaseInput { batches: vec![batch("1", true), batch("2", false)], ..form("C", "1000") }).await;
        assert_eq!(stage_of(&fx, c).await, Some(Stage::Quote), "one batch still out");
        let d = make(&fx, PurchaseInput { stage: Stage::Paid, full: "1000".into(), batches: vec![batch("1", true)], ..form("D", "1000") }).await;
        assert_eq!(stage_of(&fx, d).await, Some(Stage::Paid), "never backwards");
        assert_eq!(stage_of(&fx, make(&fx, form("E", "1000")).await).await, Some(Stage::Quote), "no batches, no advance");
    }

    #[tokio::test]
    async fn moving_back_needs_an_approver_and_a_reason_and_is_audited_with_it() {
        let Some(fx) = setup().await else { return };
        let id = make(&fx, PurchaseInput { stage: Stage::Delivered, ..form("A", "1000") }).await;
        let back = |reason: &str| PurchaseUpdate { version: 1, purchase: form("A", "1000"), reason: reason.into() };
        assert!(matches!(edit_purchase(&fx.txn, &fx.editor, id, &back("Mistake")).await, Err(AppError::Forbidden(m)) if m.contains("Approve")), "an editor can't");
        assert!(matches!(edit_purchase(&fx.txn, &fx.approver, id, &back("  ")).await, Err(AppError::BadRequest(m)) if m.contains("why")), "an approver needs a reason");
        assert_eq!(audits(&fx.txn, "UPDATE").await, 0);
        edit_purchase(&fx.txn, &fx.approver, id, &back("Delivered by mistake")).await.unwrap();
        assert_eq!(stage_of(&fx, id).await, Some(Stage::Quote));
        assert_eq!(audits(&fx.txn, "UPDATE").await, 1);
        assert_eq!(
            count(&fx.txn, "SELECT count(*) AS n FROM bmp_audit_events WHERE entity_id = $1 AND action = 'UPDATE' AND reason_sealed IS NOT NULL", id).await.unwrap(),
            1,
            "the reason is kept, sealed"
        );

        // Every batch received keeps it at Delivered, and the words say how to get out.
        let sent = make(&fx, PurchaseInput { batches: vec![batch("1", true)], ..form("B", "1000") }).await;
        let row = purchase_row(&fx.txn, sent).await.unwrap();
        assert_eq!(row.stage, Some(Stage::Delivered));
        let ask = PurchaseUpdate { version: 1, purchase: PurchaseInput { stage: Stage::Quote, ..row.input() }, reason: "Check".into() };
        assert!(matches!(edit_purchase(&fx.txn, &fx.approver, sent, &ask).await, Err(AppError::BadRequest(m)) if m.contains("untick a batch")), "every batch is received, so it stays Delivered");

        // The one-stage request: the same stage is a no-op, forward needs Edit, back needs Approve and a reason.
        let to = |version: i32, stage: Stage, reason: &str| StageRequest { version, stage, reason: reason.into() };
        set_stage(&fx.txn, &fx.editor, id, &to(2, Stage::Quote, "")).await.unwrap();
        assert_eq!(audits(&fx.txn, "UPDATE").await, 1, "the no-op wrote no row");
        set_stage(&fx.txn, &fx.editor, id, &to(2, Stage::Delivered, "")).await.unwrap();
        assert!(matches!(set_stage(&fx.txn, &fx.editor, id, &to(3, Stage::Quote, "x")).await, Err(AppError::Forbidden(_))));
        assert!(matches!(set_stage(&fx.txn, &fx.approver, id, &to(3, Stage::Quote, "")).await, Err(AppError::BadRequest(_))));
        set_stage(&fx.txn, &fx.approver, id, &to(3, Stage::Quote, "Wrong again")).await.unwrap();
        assert_eq!((stage_of(&fx, id).await, audits(&fx.txn, "UPDATE").await), (Some(Stage::Quote), 3));
    }

    #[tokio::test]
    async fn a_likely_duplicate_is_a_warning_on_create_only() {
        let Some(fx) = setup().await else { return };
        make(&fx, PurchaseInput { duplicate_ok: false, ..form("Cement", "1000") }).await;
        let at = |name: &str, d: u32, ok: bool| PurchaseInput { item_name: name.into(), delivery_date: Some(day(d)), duplicate_ok: ok, supplier: " ACME ".into(), ..form("", "1000") };
        let f = &fx;
        let create = |i: PurchaseInput| async move { create_purchase(&f.txn, &f.editor, f.project, &i).await };
        assert!(matches!(create(at("Sand", 1, false)).await, Err(AppError::Conflict(m)) if m.contains("Cement from Acme")), "same day, same supplier and net: any item");
        assert!(matches!(create(at("cement", 4, false)).await, Err(AppError::Conflict(_))), "near: same item, three days apart");
        let id = create(at("Cement", 5, false)).await.unwrap();
        create(at("Sand", 1, true)).await.unwrap();
        assert_eq!(rows_of(&fx, "bmp_purchases").await, 3, "four days apart saves, and duplicate_ok saves");
        create(PurchaseInput { discount: "1".into(), ..at("Sand", 1, false) }).await.unwrap();
        let row = purchase_row(&fx.txn, id).await.unwrap();
        edit_purchase(&fx.txn, &fx.editor, id, &update(1, PurchaseInput { delivery_date: Some(day(1)), duplicate_ok: false, ..row.input() })).await.unwrap();
    }

    #[tokio::test]
    async fn a_copy_starts_at_quote_with_no_payments_and_new_ids() {
        let Some(fx) = setup().await else { return };
        let link = insert_boq(&fx.txn, &fx.editor, fx.project, None, &item("Tile", "1", "1")).await.unwrap();
        let src = make(
            &fx,
            PurchaseInput {
                discount: "50".into(),
                down: "100".into(),
                down_date: Some(day(2)),
                full_includes_charges: true,
                boq_items: vec![link],
                charges: vec![charge("Fee", "10", true)],
                batches: vec![batch("4", true)],
                ..form("Tile", "1000")
            },
        )
        .await;
        let before = audits(&fx.txn, "CREATE").await;
        assert!(matches!(duplicate_purchase(&fx.txn, &fx.editor, Uuid::new_v4()).await, Err(AppError::NotFound(_))));
        let copy = duplicate_purchase(&fx.txn, &fx.editor, src).await.unwrap();
        assert_eq!(audits(&fx.txn, "CREATE").await, before + 1, "one CREATE row");
        let (a, b) = (purchase_row(&fx.txn, src).await.unwrap(), purchase_row(&fx.txn, copy).await.unwrap());
        assert_eq!(a.stage, Some(Stage::Delivered));
        assert_eq!((b.item_name.as_str(), b.stage, b.down.as_ref().map(|d| d.cents), b.down_date, b.full_includes_charges), ("Tile (copy)", Some(Stage::Quote), Some(0), None, Some(false)));
        assert_eq!((b.discount.as_ref().map(|d| d.cents), b.boq_items.clone(), b.charges[0].paid, b.batches[0].received), (Some(5_000), vec![link], Some(false), Some(false)));
        assert!(b.id != a.id && b.charges[0].id != a.charges[0].id && b.batches[0].id != a.batches[0].id, "new ids all round");
        let after: Value = fx.txn.query_one(stmt("SELECT after_sealed FROM bmp_audit_events WHERE entity_id = $1 AND action = 'CREATE'", vec![copy.into()])).await.unwrap().unwrap().try_get("", "after_sealed").unwrap();
        assert_eq!(vault::open(after).unwrap()["duplicated_from"], json!(src.to_string()));
    }

    #[tokio::test]
    async fn a_bulk_move_is_forward_only_and_all_or_nothing() {
        let Some(fx) = setup().await else { return };
        let a = make(&fx, form("Alpha", "1000")).await;
        let b = make(&fx, PurchaseInput { stage: Stage::Deposit, down: "50".into(), ..form("Bravo", "1000") }).await;
        let c = make(&fx, PurchaseInput { stage: Stage::Paid, full: "1000".into(), ..form("Charlie", "1000") }).await;
        let f = &fx;
        let bulk = |items: Vec<VersionedId>, stage: Stage| async move { bulk_stage(&f.txn, &f.editor, f.project, &BulkStageRequest { items, stage }).await };

        assert!(
            matches!(bulk(all_at_version(&fx, &[a, b]).await, Stage::Deposit).await, Err(AppError::BadRequest(m)) if m.contains("Alpha") && m.contains("Nothing was changed")),
            "Alpha has no down payment"
        );
        assert_eq!((stage_of(&fx, a).await, stage_of(&fx, b).await, audits(&fx.txn, "UPDATE").await), (Some(Stage::Quote), Some(Stage::Deposit), 0), "nothing moved");

        bulk(all_at_version(&fx, &[a, b, c]).await, Stage::Delivered).await.unwrap();
        assert_eq!(
            (stage_of(&fx, a).await, stage_of(&fx, b).await, stage_of(&fx, c).await),
            (Some(Stage::Delivered), Some(Stage::Delivered), Some(Stage::Paid)),
            "Paid is past Delivered and left alone"
        );
        assert_eq!(audits(&fx.txn, "UPDATE").await, 2, "one row per purchase changed");

        let both = bulk(all_at_version(&fx, &[a, b]).await, Stage::Paid).await;
        assert!(matches!(both, Err(AppError::BadRequest(m)) if m.contains("Alpha") && m.contains("Bravo")), "the failures are named");
        assert_eq!(stage_of(&fx, b).await, Some(Stage::Delivered));
        assert!(matches!(bulk(vec![VersionedId { id: a, version: 99 }], Stage::Paid).await, Err(AppError::Conflict(_))), "a stale version is a 409");
        assert!(matches!(bulk(vec![], Stage::Paid).await, Err(AppError::BadRequest(_))));
    }

    #[tokio::test]
    async fn only_native_purchases_without_files_are_deleted_and_by_an_approver_with_a_reason() {
        let Some(fx) = setup().await else { return };
        let link = insert_boq(&fx.txn, &fx.editor, fx.project, None, &item("Tile", "1", "1")).await.unwrap();
        let full = |name: &str| PurchaseInput { boq_items: vec![link], charges: vec![charge("Fee", "10", true)], batches: vec![batch("2", false)], ..form(name, "1000") };
        let (a, b, imp) = (make(&fx, full("A")).await, make(&fx, full("B")).await, imported(&fx, Some("quote")).await);
        let del = |ids: Vec<VersionedId>, reason: &str| BulkDeleteRequest { items: ids, reason: reason.into() };
        let (va, vb, vi) = (at_version(&fx, a).await, at_version(&fx, b).await, at_version(&fx, imp).await);

        assert!(matches!(delete_purchases(&fx.txn, &fx.editor, fx.project, &del(vec![va], "x")).await, Err(AppError::Forbidden(_))), "an editor can't delete");
        assert!(matches!(delete_purchases(&fx.txn, &fx.approver, fx.project, &del(vec![va], " ")).await, Err(AppError::BadRequest(_))), "a reason is needed");
        assert!(matches!(delete_purchases(&fx.txn, &fx.approver, fx.project, &del(vec![va, vi], "Mistake")).await, Err(AppError::Conflict(m)) if m.contains("imported")), "an imported purchase never goes");
        fx.txn
            .execute(stmt(
                "INSERT INTO bmp_attachments (origin, owner_type, owner_id, project_id, ordinal, file_name, size_bytes, sha256) VALUES ('native', 'purchase', $1, $2, 1, 'r.jpg', 1, repeat('a', 64))",
                vec![b.into(), fx.project.into()],
            ))
            .await
            .unwrap();
        assert!(matches!(delete_purchases(&fx.txn, &fx.approver, fx.project, &del(vec![va, vb], "Mistake")).await, Err(AppError::Conflict(m)) if m.contains("attached")), "one with a file stops them all");
        assert_eq!(rows_of(&fx, "bmp_purchases").await, 3, "all or nothing");
        fx.txn.execute(stmt("DELETE FROM bmp_attachments WHERE owner_id = $1", vec![b.into()])).await.unwrap();
        delete_purchases(&fx.txn, &fx.approver, fx.project, &del(vec![va, vb], "Entered twice")).await.unwrap();
        let left = (rows_of(&fx, "bmp_purchases").await, rows_of(&fx, "bmp_charges").await, rows_of(&fx, "bmp_batches").await, rows_of(&fx, "bmp_purchase_boq").await);
        assert_eq!(left, (1, 1, 0, 0), "the children went with them");
        assert_eq!(audits(&fx.txn, "DELETE").await, 2, "one DELETE row each");
        let sealed: Value = fx.txn.query_one(stmt("SELECT before_sealed FROM bmp_audit_events WHERE entity_id = $1 AND action = 'DELETE'", vec![a.into()])).await.unwrap().unwrap().try_get("", "before_sealed").unwrap();
        assert_eq!(vault::open(sealed).unwrap()["charges"][0]["description"], json!("Fee"), "the sealed copy holds the children");
    }

    #[tokio::test]
    async fn the_viewer_the_owner_and_the_maytungkulin_change_nothing() {
        let Some(fx) = setup().await else { return };
        let id = make(&fx, form("A", "1000")).await;
        let all = [Permission::ViewFinancial, Permission::EditFinancial, Permission::ApproveFinancial];
        let actor = fx.editor.0.id;
        let denied = [who(UserRole::OfficeAdmin, &[Permission::ViewFinancial], actor), who(UserRole::VipClient, &all, actor), who(UserRole::Maytungkulin, &all, actor)];
        for me in &denied {
            let role = me.0.role;
            let ver = VersionedId { id, version: 1 };
            assert!(matches!(create_purchase(&fx.txn, me, fx.project, &form("B", "1")).await, Err(AppError::Forbidden(_))), "{role:?} create");
            assert!(matches!(edit_purchase(&fx.txn, me, id, &update(1, form("A", "1000"))).await, Err(AppError::Forbidden(_))), "{role:?} edit");
            let one = StageRequest { version: 1, stage: Stage::Deposit, reason: String::new() };
            assert!(matches!(set_stage(&fx.txn, me, id, &one).await, Err(AppError::Forbidden(_))), "{role:?} stage");
            let many = BulkStageRequest { items: vec![ver], stage: Stage::Deposit };
            assert!(matches!(bulk_stage(&fx.txn, me, fx.project, &many).await, Err(AppError::Forbidden(_))), "{role:?} bulk stage");
            assert!(matches!(duplicate_purchase(&fx.txn, me, id).await, Err(AppError::Forbidden(_))), "{role:?} duplicate");
            let gone = BulkDeleteRequest { items: vec![ver], reason: "x".into() };
            assert!(matches!(delete_purchases(&fx.txn, me, fx.project, &gone).await, Err(AppError::Forbidden(_))), "{role:?} delete");
        }
        let nobody = BulkDeleteRequest { items: vec![], reason: "x".into() };
        assert!(matches!(delete_purchases(&fx.txn, &fx.editor, fx.project, &nobody).await, Err(AppError::Forbidden(_))), "an editor is not an approver");
    }
}
