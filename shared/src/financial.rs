//! Financial (BMP port): the V3.3 field map, the review kinds and the API shapes of Phase 13A.
//! The money rules live in `money`; this module only names things.

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::money::{self, BoqStatus, Cents, Charge, MoneyError, Purchase, Qty, Sanity, Stage, StageCounts, Totals};

/// What a V3.3 field becomes. The importer reads its known keys from `FIELDS`, and a test
/// checks that every field the register's BMP-505 rows name is here and that each column exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dest {
    /// `table.column` in the migration.
    Column(&'static str),
    /// Stored in another table or several columns (named), not one column.
    Folded(&'static str),
    /// Kept only in the sealed raw archive.
    RawOnly,
}

pub struct Field {
    /// The register row (`PARITY_REGISTER.md`).
    pub row: &'static str,
    pub entity: &'static str,
    pub key: &'static str,
    pub dest: Dest,
}

use Dest::*;

const fn f(row: &'static str, entity: &'static str, key: &'static str, dest: Dest) -> Field {
    Field { row, entity, key, dest }
}

/// Every V3.3 record field, by entity: `project`, `boq`, `purchase`, `charge`, `batch`, `income`, `audit`.
pub const FIELDS: &[Field] = &[
    f("BMP-505-PRJ-01", "project", "id", Column("bmp_projects.source_id")),
    f("BMP-505-PRJ-02", "project", "name", Column("bmp_projects.name")),
    f("BMP-505-PRJ-03", "project", "client", Column("bmp_projects.client_sealed")),
    f("BMP-505-PRJ-04", "project", "scope", Column("bmp_projects.scope")),
    f("BMP-505-PRJ-05", "project", "startDate", Column("bmp_projects.start_date")),
    f("BMP-505-PRJ-06", "project", "status", Column("bmp_projects.status")),
    f("BMP-505-PRJ-07", "project", "auditedAt", Column("bmp_projects.audited_at")),
    f("BMP-505-PRJ-08", "project", "closedAt", Column("bmp_projects.closed_at")),
    f("BMP-505-PRJ-09", "project", "auditedBy", Column("bmp_projects.audited_by_sealed")),
    f("BMP-505-PRJ-10", "project", "returnRef", Column("bmp_projects.return_ref_sealed")),
    f("BMP-505-PRJ-11", "project", "closeoutNotes", Column("bmp_projects.closeout_notes_sealed")),
    f("BMP-505-PRJ-12", "project", "returnedAmount", Column("bmp_projects.returned_cents")),
    f("BMP-505-PRJ-13", "project", "createdAt", Column("bmp_projects.source_created_at")),
    f("BMP-505-PRJ-14", "project", "_revId", RawOnly),
    f("BMP-505-BOQ-01", "boq", "id", Column("bmp_boq_items.source_id")),
    f("BMP-505-BOQ-02", "boq", "projectId", Column("bmp_boq_items.project_id")),
    f("BMP-505-BOQ-03", "boq", "itemName", Column("bmp_boq_items.item_name")),
    f("BMP-505-BOQ-04", "boq", "category", Column("bmp_boq_items.category")),
    f("BMP-505-BOQ-05", "boq", "quantity", Column("bmp_boq_items.quantity_e4")),
    f("BMP-505-BOQ-06", "boq", "unit", Column("bmp_boq_items.unit")),
    f("BMP-505-BOQ-07", "boq", "estUnitPrice", Column("bmp_boq_items.est_unit_cents")),
    f("BMP-505-BOQ-08", "boq", "estTotalPrice", Column("bmp_boq_items.est_total_cents")),
    f("BMP-505-BOQ-09", "boq", "sortOrder", Column("bmp_boq_items.sort_order")),
    f("BMP-505-BOQ-10", "boq", "_revId", RawOnly),
    f("BMP-505-BOQ-11", "boq", "qty", RawOnly),
    f("BMP-505-BOQ-12", "boq", "itemCode", RawOnly),
    f("BMP-505-BOQ-13", "boq", "createdAt", Column("bmp_boq_items.source_created_at")),
    f("BMP-505-PUR-01", "purchase", "id", Column("bmp_purchases.source_id")),
    f("BMP-505-PUR-02", "purchase", "projectId", Column("bmp_purchases.project_id")),
    f("BMP-505-PUR-03", "purchase", "boqItemIds", Folded("bmp_purchase_boq")),
    f("BMP-505-PUR-04", "purchase", "itemName", Column("bmp_purchases.item_name")),
    f("BMP-505-PUR-05", "purchase", "supplier", Column("bmp_purchases.supplier")),
    f("BMP-505-PUR-06", "purchase", "actualPrice", Column("bmp_purchases.actual_cents")),
    f("BMP-505-PUR-07", "purchase", "discount", Column("bmp_purchases.discount_cents")),
    f("BMP-505-PUR-08", "purchase", "stage", Column("bmp_purchases.stage")),
    f("BMP-505-PUR-09", "purchase", "deliveryDate", Column("bmp_purchases.delivery_date")),
    f("BMP-505-PUR-10", "purchase", "downPayment", Column("bmp_purchases.down_cents")),
    f("BMP-505-PUR-11", "purchase", "fullPayment", Column("bmp_purchases.full_cents")),
    f("BMP-505-PUR-12", "purchase", "downPaymentDate", Column("bmp_purchases.down_date")),
    f("BMP-505-PUR-13", "purchase", "fullPaymentDate", Column("bmp_purchases.full_date")),
    f("BMP-505-PUR-14", "purchase", "otherCharges", Folded("bmp_charges")),
    f("BMP-505-PUR-15", "purchase", "batches", Folded("bmp_batches")),
    f("BMP-505-PUR-16", "purchase", "attachments", Folded("bmp_attachments")),
    f("BMP-505-PUR-17", "purchase", "createdAt", Column("bmp_purchases.source_created_at")),
    f("BMP-505-PUR-18", "purchase", "_revId", RawOnly),
    f("BMP-505-PUR-19", "purchase", "category", RawOnly),
    f("BMP-505-PUR-20", "purchase", "area", RawOnly),
    f("BMP-505-PUR-21", "purchase", "boqItemId", Folded("bmp_purchase_boq")),
    f("BMP-505-CHG-01", "charge", "id", Column("bmp_charges.source_id")),
    f("BMP-505-CHG-02", "charge", "date", Column("bmp_charges.charge_date")),
    f("BMP-505-CHG-03", "charge", "description", Column("bmp_charges.description")),
    f("BMP-505-CHG-04", "charge", "amount", Column("bmp_charges.amount_cents")),
    f("BMP-505-CHG-05", "charge", "paid", Column("bmp_charges.paid")),
    f("BMP-505-BAT-01", "batch", "id", Column("bmp_batches.source_id")),
    f("BMP-505-BAT-02", "batch", "quantity", Column("bmp_batches.quantity_e4")),
    f("BMP-505-BAT-03", "batch", "unit", Column("bmp_batches.unit")),
    f("BMP-505-BAT-04", "batch", "deliveryDate", Column("bmp_batches.delivery_date")),
    f("BMP-505-BAT-05", "batch", "received", Column("bmp_batches.received")),
    f("BMP-505-INC-01", "income", "id", Column("bmp_incomes.source_id")),
    f("BMP-505-INC-02", "income", "projectId", Column("bmp_incomes.project_id")),
    f("BMP-505-INC-03", "income", "amount", Column("bmp_incomes.amount_cents")),
    f("BMP-505-INC-04", "income", "date", Column("bmp_incomes.income_date")),
    f("BMP-505-INC-05", "income", "source", Column("bmp_incomes.source_sealed")),
    f("BMP-505-INC-06", "income", "category", Column("bmp_incomes.category")),
    f("BMP-505-INC-07", "income", "notes", Column("bmp_incomes.notes_sealed")),
    f("BMP-505-INC-08", "income", "attachments", Folded("bmp_attachments")),
    f("BMP-505-INC-09", "income", "createdAt", Column("bmp_incomes.source_created_at")),
    f("BMP-505-INC-10", "income", "_revId", RawOnly),
    f("BMP-505-INC-11", "income", "originalId", Column("bmp_incomes.original_id")),
    f("BMP-505-AUD-01", "audit", "id", Column("bmp_audit_events.source_id")),
    f("BMP-505-AUD-02", "audit", "timestamp", Column("bmp_audit_events.at")),
    f("BMP-505-AUD-03", "audit", "projectId", Column("bmp_audit_events.project_id")),
    f("BMP-505-AUD-04", "audit", "entityType", Column("bmp_audit_events.entity_type")),
    f("BMP-505-AUD-05", "audit", "entityId", Column("bmp_audit_events.entity_source_id")),
    f("BMP-505-AUD-06", "audit", "action", Column("bmp_audit_events.action")),
    f("BMP-505-AUD-07", "audit", "summary", Column("bmp_audit_events.summary_sealed")),
    f("BMP-505-AUD-08", "audit", "diff", Column("bmp_audit_events.diff_sealed")),
    f("BMP-505-AUD-09", "audit", "actor", Column("bmp_audit_events.legacy_actor")),
];

/// The keys V3.3 names for one entity; anything else in a record is an unknown key.
pub fn known_keys(entity: &str) -> Vec<&'static str> {
    FIELDS.iter().filter(|f| f.entity == entity).map(|f| f.key).collect()
}

/// Top-level keys of a V3.3 export (`doBackup`).
pub const EXPORT_KEYS: &[&str] = &["version", "scope", "projects", "boq_items", "purchases", "incomes", "audit_logs", "projectId", "project"];

/// What the review queue can hold. The migration's CHECK lists the same words (a test compares them).
pub const REVIEW_KINDS: &[&str] = &[
    "UnknownKey", "UnknownCollection", "BadType", "BadDate", "BadAmount", "BadQuantity", "BadStage", "BadCategory", "BadAttachment", "BadAuditRow",
    "RoundedAmount", "RoundedQuantity", "BrokenReference", "AmbiguousFullPayment", "MissingFlag", "UndatedPayment", "EstimateMismatch", "Duplicate",
    "SourceMismatch", "Overpaid",
];

/// A review kind in plain words (a test checks every `REVIEW_KINDS` entry has some).
pub fn review_kind_words(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "UnknownKey" => "A field V3.3 doesn't name",
        "UnknownCollection" => "A list V3.3 doesn't name",
        "BadType" => "A value of the wrong type",
        "BadDate" => "A date that can't be read",
        "BadAmount" => "An amount that can't be read",
        "BadQuantity" => "A quantity that can't be read",
        "BadStage" => "A purchase stage that isn't recognised",
        "BadCategory" => "A BOQ category that isn't recognised",
        "BadAttachment" => "An attachment that can't be read",
        "BadAuditRow" => "An audit row that can't be read",
        "RoundedAmount" => "An amount rounded to whole centavos",
        "RoundedQuantity" => "A quantity rounded to four decimals",
        "BrokenReference" => "A record that points to something missing",
        "AmbiguousFullPayment" => "Unclear whether the full payment included the charges",
        "MissingFlag" => "A paid or received flag is missing",
        "UndatedPayment" => "A payment with no date",
        "EstimateMismatch" => "A BOQ total that isn't quantity times price",
        "Duplicate" => "A record that appears twice",
        "SourceMismatch" => "The same id with different details",
        "Overpaid" => "Paid more than the purchase costs",
        _ => return None,
    })
}

/// V3.3's two BOQ categories.
pub const BOQ_CATEGORIES: &[&str] = &["Common Construction Materials", "Special Materials"];

// ---- API shapes (`/api/financial/...`) ----

/// An amount as centavos and as text (`₱1,234.56`): the text is made by the engine's one formatter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Amount {
    pub cents: i64,
    pub text: String,
}

impl From<Cents> for Amount {
    fn from(c: Cents) -> Self {
        Amount { cents: c.0, text: c.format() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectRow {
    pub id: Uuid,
    pub source_id: Option<String>,
    pub origin: String,
    pub version: i32,
    pub name: String,
    pub client: String,
    pub scope: String,
    pub status: Option<String>,
    pub start_date: Option<NaiveDate>,
    pub purchases: i64,
    pub boq_items: i64,
    pub incomes: i64,
    pub open_review_items: i64,
    /// Closeout (Phase 16). `surplus` is filled by the single-project read only; the list leaves it zero.
    #[serde(default)]
    pub audited_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub closed_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub returned: Option<Amount>,
    #[serde(default)]
    pub return_ref: String,
    #[serde(default)]
    pub auditor: String,
    #[serde(default)]
    pub closeout_notes: String,
    /// Income minus paid: the closeout's default return.
    #[serde(default)]
    pub surplus: Cents,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectList {
    pub items: Vec<ProjectRow>,
    pub total: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TotalsReply {
    pub project_id: Uuid,
    pub budget: Amount,
    pub committed: Amount,
    pub paid: Amount,
    pub pending: Amount,
    pub pending_by_purchase: Amount,
    pub overpaid: Amount,
    pub committed_balance: Amount,
    pub income: Amount,
    pub cash: Amount,
    pub variance: Amount,
    /// Committed as a share of the budget, in tenths of a percent (924 = 92.4%); `None` without a budget.
    pub used_permille: Option<i64>,
    pub sanity: Sanity,
    /// Purchases whose full payment may or may not contain their charges (their paid total follows V3.3's formula).
    pub ambiguous_purchases: i64,
    pub open_review_items: i64,
    pub stage_counts: StageCounts,
    /// Purchased BOQ items, and all of them (the procurement bar).
    pub boq_done: i64,
    pub boq_total: i64,
    /// The first five items not yet purchased, in BOQ order (BMP 920-928).
    pub top_remaining: Vec<RemainingItem>,
    /// "Reconciled", or the warnings and discrepancies counted (BMP-201-10).
    pub badge: String,
}

/// The dashboard figures that come from the BOQ and its purchases, computed by the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub stage_counts: StageCounts,
    pub boq_done: i64,
    pub boq_total: i64,
    pub top_remaining: Vec<RemainingItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemainingItem {
    pub id: Uuid,
    pub name: String,
    pub total: Amount,
    pub status: BoqStatus,
}

impl TotalsReply {
    pub fn new(project_id: Uuid, t: Totals, sanity: Sanity, ambiguous_purchases: i64, open_review_items: i64, board: Board) -> Self {
        TotalsReply {
            badge: money::badge(&sanity),
            stage_counts: board.stage_counts,
            boq_done: board.boq_done,
            boq_total: board.boq_total,
            top_remaining: board.top_remaining,
            project_id,
            budget: t.budget.into(),
            committed: t.committed.into(),
            paid: t.paid.into(),
            pending: t.pending.into(),
            pending_by_purchase: t.pending_by_purchase.into(),
            overpaid: t.overpaid.into(),
            committed_balance: t.committed_balance.into(),
            income: t.income.into(),
            cash: t.cash.into(),
            variance: t.variance.into(),
            used_permille: t.used_permille,
            sanity,
            ambiguous_purchases,
            open_review_items,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewRow {
    pub id: Uuid,
    pub kind: String,
    pub collection: String,
    pub source_key: String,
    pub detail: String,
    pub status: String,
    pub reason: Option<String>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub resolved_by: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewList {
    pub items: Vec<ReviewRow>,
    pub total: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolveRequest {
    pub reason: String,
}

// ---- Phase 14A: projects and BOQ writes ----

/// A project's form. Edits change these four fields only (D-79).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectInput {
    pub name: String,
    pub client: Option<String>,
    pub scope: Option<String>,
    pub start_date: Option<NaiveDate>,
}

/// An edit: the form plus the version the person saw (a stale one is a 409).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectUpdate {
    pub version: i32,
    #[serde(flatten)]
    pub project: ProjectInput,
}

/// A BOQ item's form. Money and quantity arrive as text and go through the engine (D-78).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoqInput {
    pub item_name: String,
    pub category: Option<String>,
    pub quantity: String,
    pub unit: Option<String>,
    pub unit_price: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoqUpdate {
    pub version: i32,
    #[serde(flatten)]
    pub item: BoqInput,
}

/// A move to a 0-based place in the project's list (a place past the end means the end).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveRequest {
    pub to: usize,
    pub version: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeleteRequest {
    pub reason: String,
    pub version: i32,
}

// ------------------------------------------------------------------ approved links to the operational workspaces (Phase 17, D-93)

/// The Financial project a Construction project names. Filled only for someone with Financial View (D-95).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FinancialLink {
    pub project_id: Uuid,
    pub name: String,
}

/// `PUT /api/work-items/{id}/financial-link`: `None` unlinks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkLinkRequest {
    pub project_id: Option<Uuid>,
}

/// `PUT /api/maintenance/residential/replacements/{id}/purchase-link`: `None` unlinks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PurchaseLinkRequest {
    pub purchase_id: Option<Uuid>,
}

/// A linked Construction project the caller can open. No amounts cross over.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkedWork {
    pub id: Uuid,
    pub title: String,
    pub status: crate::WorkStatus,
}

/// `GET /api/financial/projects/{id}/links`
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectLinks {
    pub work: Vec<LinkedWork>,
}

/// A linked replacement request the caller can open.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkedReplacement {
    pub id: Uuid,
    /// The unit or asset label (`None` for an imported request that matched no equipment).
    pub label: Option<String>,
    pub stage: Option<crate::residential_assets::ReplacementStage>,
}

/// `GET /api/financial/purchases/{id}/links`
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PurchaseLinks {
    pub replacements: Vec<LinkedReplacement>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoqRow {
    pub id: Uuid,
    pub version: i32,
    pub origin: String,
    pub name: String,
    pub category: Option<String>,
    /// The stored quantity as text (`Qty::format`); `None` when an import left it unreadable or missing.
    pub quantity: Option<String>,
    pub unit: Option<String>,
    pub unit_price: Option<Amount>,
    pub total: Option<Amount>,
    pub status: BoqStatus,
    pub sort_order: Option<i32>,
}

/// Field name to the words shown to the person.
pub type FieldErrors = BTreeMap<String, String>;

pub const MAX_PROJECT_NAME: usize = 200;
pub const MAX_PROJECT_TEXT: usize = 2000;
pub const MAX_ITEM_NAME: usize = 200;
pub const MAX_UNIT: usize = 20;
pub const DEFAULT_UNIT: &str = "pcs";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidProject {
    pub name: String,
    pub client: String,
    pub scope: String,
    pub start_date: Option<NaiveDate>,
}

pub fn validate_project(input: &ProjectInput) -> Result<ValidProject, FieldErrors> {
    let mut errs = FieldErrors::new();
    let name = input.name.trim().to_string();
    if name.is_empty() {
        errs.insert("name".into(), "Give the project a name.".into());
    } else if name.chars().count() > MAX_PROJECT_NAME {
        errs.insert("name".into(), format!("Keep the name under {MAX_PROJECT_NAME} characters."));
    }
    let text = |v: &Option<String>, field: &str, errs: &mut FieldErrors| {
        let t = v.as_deref().unwrap_or_default().trim().to_string();
        if t.chars().count() > MAX_PROJECT_TEXT {
            errs.insert(field.into(), format!("Keep this under {MAX_PROJECT_TEXT} characters."));
        }
        t
    };
    let client = text(&input.client, "client", &mut errs);
    let scope = text(&input.scope, "scope", &mut errs);
    if !errs.is_empty() {
        return Err(errs);
    }
    Ok(ValidProject { name, client, scope, start_date: input.start_date })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidBoq {
    pub name: String,
    pub category: String,
    pub unit: String,
    pub quantity: Qty,
    pub unit_price: Cents,
    /// Unit price times quantity, computed here and never taken from the client (D-78).
    pub total: Cents,
}

/// The one BOQ rule for every path (D-78; BMP-716-02/03). Pure, so the page can preview it on blur.
pub fn validate_boq(input: &BoqInput) -> Result<ValidBoq, FieldErrors> {
    let mut errs = FieldErrors::new();
    let name = input.item_name.trim().to_string();
    if name.is_empty() {
        errs.insert("item_name".into(), "Say what the item is.".into());
    } else if name.chars().count() > MAX_ITEM_NAME {
        errs.insert("item_name".into(), format!("Keep the name under {MAX_ITEM_NAME} characters."));
    }
    let category = match input.category.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        None => BOQ_CATEGORIES[0].to_string(),
        Some(c) if BOQ_CATEGORIES.contains(&c) => c.to_string(),
        Some(_) => {
            errs.insert("category".into(), "Pick one of the two categories.".into());
            String::new()
        }
    };
    let unit = match input.unit.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
        None => DEFAULT_UNIT.to_string(),
        Some(u) if u.chars().count() <= MAX_UNIT => u.to_string(),
        Some(_) => {
            errs.insert("unit".into(), format!("Keep the unit under {MAX_UNIT} characters."));
            String::new()
        }
    };
    let quantity = match Qty::parse_input(&input.quantity) {
        Ok(q) if q.is_positive() => Some(q),
        Ok(_) => {
            errs.insert("quantity".into(), "The quantity must be more than zero.".into());
            None
        }
        Err(e) => {
            errs.insert("quantity".into(), e.to_string());
            None
        }
    };
    let unit_price = match Cents::parse_input(&input.unit_price) {
        Ok(c) if c.0 > 0 => Some(c),
        Ok(_) => {
            errs.insert("unit_price".into(), "The unit price must be more than zero.".into());
            None
        }
        Err(e) => {
            errs.insert("unit_price".into(), e.to_string());
            None
        }
    };
    let total = match (quantity, unit_price) {
        (Some(q), Some(u)) => match u.mul_qty(q) {
            Ok(t) => Some(t),
            Err(e) => {
                errs.insert("total".into(), e.to_string());
                None
            }
        },
        _ => None,
    };
    if let (true, Some(quantity), Some(unit_price), Some(total)) = (errs.is_empty(), quantity, unit_price, total) {
        return Ok(ValidBoq { name, category, unit, quantity, unit_price, total });
    }
    Err(errs)
}

// ---- Phase 15A: purchases ----

pub const MAX_SUPPLIER: usize = 200;
pub const MAX_CHARGE_TEXT: usize = 200;

/// One extra charge on a purchase. `id` names an existing charge; none means a new one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChargeInput {
    pub id: Option<Uuid>,
    pub date: Option<NaiveDate>,
    pub description: String,
    pub amount: String,
    pub paid: bool,
}

/// One delivery batch. The unit may be blank.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchInput {
    pub id: Option<Uuid>,
    pub quantity: String,
    pub unit: String,
    pub date: Option<NaiveDate>,
    pub received: bool,
}

/// A purchase's form. Money and quantities arrive as text and go through the engine (D-78, D-80).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PurchaseInput {
    pub item_name: String,
    pub supplier: String,
    pub actual: String,
    pub discount: String,
    pub stage: Stage,
    pub delivery_date: Option<NaiveDate>,
    pub down: String,
    pub down_date: Option<NaiveDate>,
    pub full: String,
    pub full_date: Option<NaiveDate>,
    pub full_includes_charges: bool,
    pub boq_items: Vec<Uuid>,
    pub charges: Vec<ChargeInput>,
    pub batches: Vec<BatchInput>,
    /// Save although it looks like a purchase already there (D-82). Only a create reads it.
    #[serde(default)]
    pub duplicate_ok: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PurchaseUpdate {
    pub version: i32,
    #[serde(flatten)]
    pub purchase: PurchaseInput,
    /// Needed only when the stage moves back (D-81).
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageRequest {
    pub version: i32,
    pub stage: Stage,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionedId {
    pub id: Uuid,
    pub version: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BulkStageRequest {
    pub items: Vec<VersionedId>,
    pub stage: Stage,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BulkDeleteRequest {
    pub items: Vec<VersionedId>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidCharge {
    pub id: Option<Uuid>,
    pub date: Option<NaiveDate>,
    pub description: String,
    pub amount: Cents,
    pub paid: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidBatch {
    pub id: Option<Uuid>,
    pub quantity: Qty,
    /// Empty when none was given.
    pub unit: String,
    pub date: Option<NaiveDate>,
    pub received: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidPurchase {
    pub item_name: String,
    pub supplier: String,
    pub actual: Cents,
    pub discount: Cents,
    pub stage: Stage,
    pub delivery_date: NaiveDate,
    pub down: Cents,
    pub down_date: Option<NaiveDate>,
    pub full: Cents,
    pub full_date: Option<NaiveDate>,
    pub full_includes_charges: bool,
    pub boq_items: Vec<Uuid>,
    pub charges: Vec<ValidCharge>,
    pub batches: Vec<ValidBatch>,
}

impl ValidPurchase {
    pub fn money(&self) -> Purchase {
        Purchase {
            actual: Some(self.actual),
            discount: Some(self.discount),
            down: Some(self.down),
            full: Some(self.full),
            full_includes_charges: Some(self.full_includes_charges),
            charges: self.charges.iter().map(|c| Charge { amount: c.amount, paid: Some(c.paid) }).collect(),
        }
    }

    pub fn net(&self) -> Cents {
        Cents(self.actual.0 - self.discount.0)
    }
}

fn required(errs: &mut FieldErrors, key: &str, value: &str, need: &str, max: usize) -> String {
    let t = value.trim().to_string();
    if t.is_empty() {
        errs.insert(key.into(), need.into());
    } else if t.chars().count() > max {
        errs.insert(key.into(), format!("Keep this under {max} characters."));
    }
    t
}

/// An amount box. With `need`, a blank or zero amount is refused in those words; without it a blank is zero.
fn amount_field(errs: &mut FieldErrors, key: &str, text: &str, need: Option<&str>, label: &str) -> Cents {
    if text.trim().is_empty() {
        if let Some(need) = need {
            errs.insert(key.into(), need.into());
        }
        return Cents::ZERO;
    }
    match Cents::parse_input(text) {
        Ok(c) if c.0 == 0 && need.is_some() => {
            errs.insert(key.into(), need.unwrap_or_default().into());
            c
        }
        Ok(c) => c,
        Err(e) => {
            errs.insert(key.into(), format!("{label}{e}"));
            Cents::ZERO
        }
    }
}

/// The one purchase rule for every path (D-80; BMP-265-06/08/09/10, 716-04/05/06/08). Pure, so the page can preview it.
pub fn validate_purchase(i: &PurchaseInput) -> Result<ValidPurchase, FieldErrors> {
    let mut errs = FieldErrors::new();
    let item_name = required(&mut errs, "item_name", &i.item_name, "Say what the item is.", MAX_ITEM_NAME);
    let supplier = required(&mut errs, "supplier", &i.supplier, "Say who the supplier is.", MAX_SUPPLIER);
    let actual = amount_field(&mut errs, "actual", &i.actual, Some("The actual price must be more than zero."), "Actual price: ");
    let discount = amount_field(&mut errs, "discount", &i.discount, None, "Discount: ");
    if !errs.contains_key("actual") && !errs.contains_key("discount") && discount > actual {
        errs.insert("discount".into(), "The discount can't be more than the price.".into());
    }
    let down = amount_field(&mut errs, "down", &i.down, None, "Down payment: ");
    let full = amount_field(&mut errs, "full", &i.full, None, "Full payment: ");
    if i.delivery_date.is_none() {
        errs.insert("delivery_date".into(), "Pick the delivery date.".into());
    }
    let mut boq_items: Vec<Uuid> = vec![];
    for id in &i.boq_items {
        if !boq_items.contains(id) {
            boq_items.push(*id);
        }
    }
    let mut charges = vec![];
    for (n, c) in i.charges.iter().enumerate() {
        let n = n + 1;
        let description = required(&mut errs, &format!("charges.{n}.description"), &c.description, &format!("Charge {n}: describe the charge."), MAX_CHARGE_TEXT);
        let need = format!("Charge {n}: enter an amount above zero.");
        let amount = amount_field(&mut errs, &format!("charges.{n}.amount"), &c.amount, Some(&need), &format!("Charge {n}: "));
        charges.push(ValidCharge { id: c.id, date: c.date, description, amount, paid: c.paid });
    }
    let mut batches = vec![];
    for (n, b) in i.batches.iter().enumerate() {
        let n = n + 1;
        let quantity = match Qty::parse_input(&b.quantity) {
            Ok(q) if q.is_positive() => q,
            Ok(_) | Err(MoneyError::Empty) => {
                errs.insert(format!("batches.{n}.quantity"), format!("Batch {n}: enter a quantity above zero."));
                Qty::default()
            }
            Err(e) => {
                errs.insert(format!("batches.{n}.quantity"), format!("Batch {n}: {e}"));
                Qty::default()
            }
        };
        let unit = b.unit.trim().to_string();
        if unit.chars().count() > MAX_UNIT {
            errs.insert(format!("batches.{n}.unit"), format!("Batch {n}: keep the unit under {MAX_UNIT} characters."));
        }
        batches.push(ValidBatch { id: b.id, quantity, unit, date: b.date, received: b.received });
    }
    match (errs.is_empty(), i.delivery_date) {
        (true, Some(delivery_date)) => Ok(ValidPurchase {
            item_name,
            supplier,
            actual,
            discount,
            stage: i.stage,
            delivery_date,
            down,
            down_date: i.down_date,
            full,
            full_date: i.full_date,
            full_includes_charges: i.full_includes_charges,
            boq_items,
            charges,
            batches,
        }),
        _ => Err(errs),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChargeRow {
    pub id: Uuid,
    pub origin: String,
    pub version: i32,
    pub date: Option<NaiveDate>,
    pub description: String,
    pub amount: Amount,
    /// `None` for an imported charge whose flag was missing (V3.3 counts it as paid).
    pub paid: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchRow {
    pub id: Uuid,
    pub origin: String,
    pub version: i32,
    /// The stored quantity as text (`Qty::format`).
    pub quantity: String,
    pub unit: Option<String>,
    pub date: Option<NaiveDate>,
    pub received: Option<bool>,
}

/// A purchase as stored, with the figures the engine works out from it (never from the page).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PurchaseRow {
    pub id: Uuid,
    pub origin: String,
    pub version: i32,
    pub project_id: Uuid,
    pub item_name: String,
    pub supplier: Option<String>,
    pub actual: Option<Amount>,
    pub discount: Option<Amount>,
    pub stage: Option<Stage>,
    pub delivery_date: Option<NaiveDate>,
    pub down: Option<Amount>,
    pub down_date: Option<NaiveDate>,
    pub full: Option<Amount>,
    pub full_date: Option<NaiveDate>,
    pub full_includes_charges: Option<bool>,
    pub boq_items: Vec<Uuid>,
    pub charges: Vec<ChargeRow>,
    pub batches: Vec<BatchRow>,
    pub effective: Cents,
    pub paid: Cents,
    /// `max(0, effective - paid)`.
    pub balance: Cents,
    pub overpaid: Cents,
    pub batches_received: u32,
    pub batches_total: u32,
    pub next_stage: Option<Stage>,
    /// Why the purchase can't move to `next_stage` yet.
    pub gate: Option<String>,
    pub created_at: DateTime<Utc>,
    /// Receipt files, in order (Phase 16).
    #[serde(default)]
    pub files: Vec<AttachmentRow>,
}

impl PurchaseRow {
    /// The engine's view of the stored money (an unknown amount counts as zero, as in V3.3).
    pub fn money(&self) -> Purchase {
        let cents = |a: &Option<Amount>| a.as_ref().map(|a| Cents(a.cents));
        Purchase {
            actual: cents(&self.actual),
            discount: cents(&self.discount),
            down: cents(&self.down),
            full: cents(&self.full),
            full_includes_charges: self.full_includes_charges,
            charges: self.charges.iter().map(|c| Charge { amount: Cents(c.amount.cents), paid: c.paid }).collect(),
        }
    }

    /// The purchase as the form sends it, to be changed and sent back (and what a copy starts from).
    pub fn input(&self) -> PurchaseInput {
        let text = |a: &Option<Amount>| a.as_ref().map(|a| a.text.clone()).unwrap_or_default();
        PurchaseInput {
            item_name: self.item_name.clone(),
            supplier: self.supplier.clone().unwrap_or_default(),
            actual: text(&self.actual),
            discount: text(&self.discount),
            stage: self.stage.unwrap_or(Stage::Quote),
            delivery_date: self.delivery_date,
            down: text(&self.down),
            down_date: self.down_date,
            full: text(&self.full),
            full_date: self.full_date,
            full_includes_charges: self.full_includes_charges.unwrap_or(false),
            boq_items: self.boq_items.clone(),
            charges: self
                .charges
                .iter()
                .map(|c| ChargeInput { id: Some(c.id), date: c.date, description: c.description.clone(), amount: c.amount.text.clone(), paid: c.paid.unwrap_or(true) })
                .collect(),
            batches: self
                .batches
                .iter()
                .map(|b| BatchInput { id: Some(b.id), quantity: b.quantity.clone(), unit: b.unit.clone().unwrap_or_default(), date: b.date, received: b.received.unwrap_or(false) })
                .collect(),
            duplicate_ok: true,
        }
    }

    /// Works out the figures from the stored fields; the one place they are derived.
    pub fn settle(&mut self) -> Result<(), MoneyError> {
        let m = self.money();
        let (effective, paid) = (m.effective_price()?, m.paid()?);
        self.effective = effective;
        self.paid = paid;
        self.balance = effective.checked_sub(paid)?.at_least_zero();
        self.overpaid = paid.checked_sub(effective)?.at_least_zero();
        self.batches_total = self.batches.len() as u32;
        self.batches_received = self.batches.iter().filter(|b| b.received == Some(true)).count() as u32;
        self.next_stage = self.stage.and_then(|s| Stage::ALL.get(usize::from(s.rank()) + 1).copied());
        self.gate = self
            .next_stage
            .and_then(|n| money::stage_gate(n, effective, m.down.unwrap_or_default(), m.full.unwrap_or_default()))
            .map(str::to_string);
        Ok(())
    }
}

/// The procurement summary (BMP-258-02): committed counts quotes (D-75).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcurementSummary {
    pub committed: Cents,
    pub down: Cents,
    /// Full payments without the charges they contained.
    pub full: Cents,
    pub paid_charges: Cents,
    pub paid: Cents,
    /// `max(0, committed - paid)`.
    pub balance: Cents,
}

pub fn summarize(rows: &[PurchaseRow]) -> Result<ProcurementSummary, MoneyError> {
    let mut s = ProcurementSummary { committed: Cents::ZERO, down: Cents::ZERO, full: Cents::ZERO, paid_charges: Cents::ZERO, paid: Cents::ZERO, balance: Cents::ZERO };
    for r in rows {
        let m = r.money();
        let p = m.payment()?;
        s.committed = s.committed.checked_add(m.effective_price()?)?;
        s.down = s.down.checked_add(p.down)?;
        s.full = s.full.checked_add(p.full_excl_charges)?;
        s.paid_charges = s.paid_charges.checked_add(p.paid_charges)?;
        s.paid = s.paid.checked_add(p.total)?;
    }
    s.balance = s.committed.checked_sub(s.paid)?.at_least_zero();
    Ok(s)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PurchaseBoard {
    pub purchases: Vec<PurchaseRow>,
    pub summary: ProcurementSummary,
}

// ---- Phase 16A: incomes, receipt files, closeout ----

pub const MAX_SOURCE: usize = 200;
pub const MAX_CATEGORY: usize = 60;
pub const MAX_NOTES: usize = 2000;

/// An income's form. The amount arrives as text and goes through the engine (D-84).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IncomeInput {
    pub date: Option<NaiveDate>,
    pub amount: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub notes: String,
    /// Save although it looks like an income already there. Only a create reads it.
    #[serde(default)]
    pub duplicate_ok: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IncomeUpdate {
    pub version: i32,
    #[serde(flatten)]
    pub income: IncomeInput,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidIncome {
    pub date: NaiveDate,
    pub amount: Cents,
    pub source: String,
    pub category: String,
    pub notes: String,
}

/// The one income rule for every path (D-84; BMP-289-01/02, 716-07). Pure, so the page can preview it.
pub fn validate_income(i: &IncomeInput) -> Result<ValidIncome, FieldErrors> {
    let mut errs = FieldErrors::new();
    let text = |errs: &mut FieldErrors, key: &str, value: &str, max: usize| {
        let t = value.trim().to_string();
        if t.chars().count() > max {
            errs.insert(key.into(), format!("Keep this under {max} characters."));
        }
        t
    };
    let source = text(&mut errs, "source", &i.source, MAX_SOURCE);
    let category = text(&mut errs, "category", &i.category, MAX_CATEGORY);
    let notes = text(&mut errs, "notes", &i.notes, MAX_NOTES);
    let amount = amount_field(&mut errs, "amount", &i.amount, Some("The amount must be more than zero."), "Amount: ");
    if i.date.is_none() {
        errs.insert("date".into(), "Pick the date.".into());
    }
    match (errs.is_empty(), i.date) {
        (true, Some(date)) => Ok(ValidIncome { date, amount, source, category, notes }),
        _ => Err(errs),
    }
}

/// A receipt file's record. The picture's SHA-256 is never in a reply.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttachmentRow {
    pub id: Uuid,
    pub origin: String,
    /// What a removal sends back (nothing edits a file, so it stays 1).
    #[serde(default = "one")]
    pub version: i32,
    /// `purchase` or `income`.
    pub owner_type: String,
    pub owner_id: Uuid,
    pub ordinal: i32,
    pub file_name: String,
    pub content_type: Option<String>,
    pub size_bytes: i64,
    /// False for an imported file that wasn't in the backup.
    pub stored: bool,
    pub created_at: DateTime<Utc>,
}

fn one() -> i32 {
    1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttachRequest {
    pub data_url: String,
    /// Attach although the same picture is already on another record of the project.
    #[serde(default)]
    pub duplicate_ok: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IncomeRow {
    pub id: Uuid,
    pub origin: String,
    pub version: i32,
    pub project_id: Uuid,
    pub date: Option<NaiveDate>,
    pub amount: Option<Amount>,
    pub source: Option<String>,
    pub category: Option<String>,
    pub notes: Option<String>,
    #[serde(default)]
    pub files: Vec<AttachmentRow>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CloseoutStatus {
    /// Audited and reconciled.
    Audited,
    /// Completed: the leftovers were returned.
    Completed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloseoutRequest {
    pub version: i32,
    pub status: CloseoutStatus,
    /// Completed only: text through the engine; blank means the whole surplus.
    #[serde(default)]
    pub returned: String,
    /// Completed only: blank means today in Manila.
    pub return_date: Option<NaiveDate>,
    #[serde(default)]
    pub reference: String,
    #[serde(default)]
    pub auditor: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReopenRequest {
    pub version: i32,
    pub reason: String,
}

/// The field words as one line, for a 400.
pub fn field_words(errs: &FieldErrors) -> String {
    errs.values().cloned().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_field_map_has_the_register_counts() {
        let n = |e: &str| FIELDS.iter().filter(|f| f.entity == e).count();
        assert_eq!([n("project"), n("boq"), n("purchase"), n("charge"), n("batch"), n("income"), n("audit")], [14, 13, 21, 5, 5, 11, 9]);
        let mut rows: Vec<&str> = FIELDS.iter().map(|f| f.row).collect();
        rows.sort();
        rows.dedup();
        assert_eq!(rows.len(), FIELDS.len(), "a register row is named twice");
        assert!(known_keys("purchase").contains(&"otherCharges") && !known_keys("purchase").contains(&"notes"));
    }

    #[test]
    fn every_review_kind_has_words() {
        for k in REVIEW_KINDS {
            let w = review_kind_words(k).unwrap_or_else(|| panic!("{k} has no words"));
            assert!(w.len() > 8 && w != *k, "{k}: {w}");
        }
        assert!(review_kind_words("Nope").is_none());
    }

    fn boq(name: &str, qty: &str, price: &str) -> BoqInput {
        BoqInput { item_name: name.into(), category: None, quantity: qty.into(), unit: None, unit_price: price.into() }
    }

    #[test]
    fn a_boq_item_is_checked_by_one_rule_with_the_engines_money_and_quantity() {
        let ok = validate_boq(&boq("  Cement  ", "1,500", "\u{20b1}1,500")).unwrap();
        assert_eq!((ok.name.as_str(), ok.unit.as_str(), ok.category.as_str()), ("Cement", "pcs", "Common Construction Materials"));
        assert_eq!((ok.quantity, ok.unit_price), (Qty(15_000_000), Cents(150_000)));
        assert_eq!(ok.total, Cents(225_000_000), "1,500 x 1,500 is computed here");
        let expr = validate_boq(&BoqInput { category: Some("Special Materials".into()), unit: Some("bags".into()), ..boq("Sand", "5/2", "100+50") }).unwrap();
        assert_eq!((expr.quantity, expr.unit_price, expr.total, expr.category.as_str()), (Qty(25_000), Cents(15_000), Cents(37_500), "Special Materials"));
    }

    #[test]
    fn each_refusal_names_its_field() {
        let fields = |i: BoqInput| validate_boq(&i).unwrap_err().keys().cloned().collect::<Vec<_>>();
        assert_eq!(fields(boq("   ", "1", "1")), vec!["item_name"], "a blank name");
        assert_eq!(fields(boq("A", "0", "1")), vec!["quantity"], "a zero quantity");
        assert_eq!(fields(boq("A", "-1", "1")), vec!["quantity"], "a negative quantity");
        assert_eq!(fields(boq("A", "", "1")), vec!["quantity"], "a missing quantity");
        assert_eq!(fields(boq("A", "1", "0")), vec!["unit_price"], "a zero unit price");
        assert_eq!(fields(boq("A", "1", "-1")), vec!["unit_price"]);
        assert_eq!(validate_boq(&boq("A", "1.23456", "1")).unwrap().quantity, Qty(12_346), "eval_qty rounds a fifth decimal, so it is accepted");
        assert_eq!(fields(BoqInput { category: Some("Other".into()), ..boq("A", "1", "1") }), vec!["category"]);
        let errs = validate_boq(&boq("", "0", "0")).unwrap_err();
        assert_eq!(errs.len(), 3, "every refusal is reported at once");
        assert!(field_words(&errs).contains("Say what the item is."));
    }

    #[test]
    fn a_project_needs_a_name_and_fits_its_limits() {
        let p = |name: &str| ProjectInput { name: name.into(), client: Some(" Client ".into()), scope: None, start_date: None };
        let ok = validate_project(&p("  Tower  ")).unwrap();
        assert_eq!((ok.name.as_str(), ok.client.as_str(), ok.scope.as_str()), ("Tower", "Client", ""));
        assert!(validate_project(&p("  ")).unwrap_err().contains_key("name"));
        assert!(validate_project(&p(&"x".repeat(201))).unwrap_err().contains_key("name"));
        let long = ProjectInput { name: "A".into(), client: None, scope: Some("x".repeat(2001)), start_date: None };
        assert!(validate_project(&long).unwrap_err().contains_key("scope"));
    }

    fn purchase(item: &str, actual: &str) -> PurchaseInput {
        PurchaseInput {
            item_name: item.into(),
            supplier: " Acme ".into(),
            actual: actual.into(),
            discount: String::new(),
            stage: Stage::Quote,
            delivery_date: NaiveDate::from_ymd_opt(2026, 3, 1),
            down: String::new(),
            down_date: None,
            full: String::new(),
            full_date: None,
            full_includes_charges: false,
            boq_items: vec![],
            charges: vec![],
            batches: vec![],
            duplicate_ok: false,
        }
    }

    fn charge(description: &str, amount: &str) -> ChargeInput {
        ChargeInput { id: None, date: None, description: description.into(), amount: amount.into(), paid: true }
    }

    fn batch(quantity: &str) -> BatchInput {
        BatchInput { id: None, quantity: quantity.into(), unit: String::new(), date: None, received: false }
    }

    #[test]
    fn a_purchase_is_checked_by_one_rule_with_the_engines_money() {
        let ok = validate_purchase(&PurchaseInput { discount: "1,000".into(), down: "100+50".into(), charges: vec![charge(" Hauling ", "\u{20b1}1,500")], batches: vec![batch("1,500")], ..purchase("  Cement ", "15,354 - 155") }).unwrap();
        assert_eq!((ok.item_name.as_str(), ok.supplier.as_str()), ("Cement", "Acme"));
        assert_eq!((ok.actual, ok.discount, ok.down, ok.full), (Cents(1_519_900), Cents(100_000), Cents(15_000), Cents(0)), "blank is zero, and 100+50 is an expression");
        assert_eq!((ok.charges[0].description.as_str(), ok.charges[0].amount, ok.batches[0].quantity), ("Hauling", Cents(150_000), Qty(15_000_000)));
        assert_eq!(ok.net(), Cents(1_419_900));
        assert_eq!(ok.money().effective_price().unwrap(), Cents(1_569_900), "the net price plus the charges");
    }

    #[test]
    fn each_purchase_refusal_names_its_field() {
        let fields = |i: PurchaseInput| validate_purchase(&i).unwrap_err().keys().cloned().collect::<Vec<_>>();
        assert_eq!(fields(purchase("  ", "1")), vec!["item_name"]);
        assert_eq!(fields(PurchaseInput { supplier: " ".into(), ..purchase("A", "1") }), vec!["supplier"]);
        assert_eq!(fields(PurchaseInput { delivery_date: None, ..purchase("A", "1") }), vec!["delivery_date"]);
        assert_eq!(fields(purchase("A", "0")), vec!["actual"], "a zero price");
        assert_eq!(fields(purchase("A", "")), vec!["actual"], "a blank price");
        assert_eq!(fields(purchase("A", "-5")), vec!["actual"], "a negative price is refused, not clamped");
        assert_eq!(fields(PurchaseInput { discount: "11".into(), ..purchase("A", "10") }), vec!["discount"], "a discount above the price");
        assert!(validate_purchase(&PurchaseInput { discount: "10".into(), ..purchase("A", "10") }).is_ok(), "a discount equal to the price is allowed");
        assert_eq!(fields(PurchaseInput { down: "-1".into(), ..purchase("A", "10") }), vec!["down"]);
        assert_eq!(fields(PurchaseInput { full: "x".into(), ..purchase("A", "10") }), vec!["full"]);
        let bad = PurchaseInput { charges: vec![charge("ok", "5"), charge("  ", "5"), charge("x", "0")], batches: vec![batch("1"), batch("0")], ..purchase("A", "10") };
        let errs = validate_purchase(&bad).unwrap_err();
        assert_eq!(errs.keys().cloned().collect::<Vec<_>>(), vec!["batches.2.quantity", "charges.2.description", "charges.3.amount"]);
        assert_eq!(errs["charges.3.amount"], "Charge 3: enter an amount above zero.", "a bad charge is refused by line, never dropped");
        assert!(field_words(&errs).contains("Batch 2: enter a quantity above zero."));
        let all = validate_purchase(&PurchaseInput { supplier: String::new(), ..purchase("", "0") }).unwrap_err();
        assert_eq!(all.len(), 3, "every refusal is reported at once");
    }

    #[test]
    fn linked_items_are_listed_once_and_blank_units_are_allowed() {
        let id = Uuid::from_u128(7);
        let ok = validate_purchase(&PurchaseInput { boq_items: vec![id, id], batches: vec![batch("2")], ..purchase("A", "10") }).unwrap();
        assert_eq!((ok.boq_items, ok.batches[0].unit.as_str()), (vec![id], ""));
    }

    fn row(actual: i64, discount: i64, down: i64, full: i64, stage: Stage, charges: &[(i64, Option<bool>)]) -> PurchaseRow {
        let amount = |c: i64| Some(Amount::from(Cents(c)));
        let mut r = PurchaseRow {
            id: Uuid::nil(),
            origin: "native".into(),
            version: 1,
            project_id: Uuid::nil(),
            item_name: "A".into(),
            supplier: Some("S".into()),
            actual: amount(actual),
            discount: amount(discount),
            stage: Some(stage),
            delivery_date: None,
            down: amount(down),
            down_date: None,
            full: amount(full),
            full_date: None,
            full_includes_charges: Some(false),
            boq_items: vec![],
            charges: charges
                .iter()
                .map(|(a, paid)| ChargeRow { id: Uuid::nil(), origin: "native".into(), version: 1, date: None, description: "c".into(), amount: Cents(*a).into(), paid: *paid })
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
            created_at: DateTime::<Utc>::UNIX_EPOCH,
            files: vec![],
        };
        r.settle().unwrap();
        r
    }

    #[test]
    fn a_row_settles_its_figures_and_names_what_blocks_the_next_stage() {
        let r = row(100_000, 10_000, 0, 0, Stage::Quote, &[(20_000, Some(false))]);
        assert_eq!((r.effective, r.paid, r.balance, r.overpaid, r.next_stage), (Cents(110_000), Cents(0), Cents(110_000), Cents(0), Some(Stage::Deposit)));
        assert_eq!(r.gate.as_deref(), Some("Record a down payment before setting Deposit"));
        let paid = row(100_000, 0, 50_000, 60_000, Stage::Delivered, &[]);
        assert_eq!((paid.balance, paid.overpaid, paid.gate), (Cents(0), Cents(10_000), None), "overpaid is shown, not refused");
        let short = row(100_000, 0, 100_000, 0, Stage::Delivered, &[(20_000, Some(false))]);
        assert_eq!(short.gate.as_deref(), Some("Record remaining payment before setting Paid"), "the paid gate sees the charges (H-02)");
        assert_eq!(row(1, 0, 0, 0, Stage::Paid, &[]).next_stage, None);
    }

    #[test]
    fn the_procurement_summary_follows_the_engine() {
        let rows = [row(100_000, 0, 30_000, 0, Stage::Deposit, &[]), row(50_000, 0, 0, 55_000, Stage::Paid, &[(5_000, Some(true))])];
        let s = summarize(&rows).unwrap();
        assert_eq!((s.committed, s.down, s.paid), (Cents(155_000), Cents(30_000), Cents(90_000)), "the second row's charge is paid on top of its full payment");
        assert_eq!((s.full, s.paid_charges, s.balance), (Cents(55_000), Cents(5_000), Cents(65_000)));
        assert_eq!(s.down.0 + s.full.0 + s.paid_charges.0, s.paid.0);
        assert_eq!(summarize(&[]).unwrap().committed, Cents::ZERO);
    }

    #[test]
    fn amounts_carry_their_text() {
        let a: Amount = Cents(123_456).into();
        assert_eq!((a.cents, a.text.as_str()), (123_456, "\u{20b1}1,234.56"));
    }

    fn income(amount: &str) -> IncomeInput {
        IncomeInput { date: NaiveDate::from_ymd_opt(2026, 3, 1), amount: amount.into(), source: " Client ".into(), category: String::new(), notes: String::new(), duplicate_ok: false }
    }

    #[test]
    fn an_income_is_checked_by_one_rule_with_the_engines_money() {
        let ok = validate_income(&IncomeInput { category: " Down ".into(), ..income("1,500") }).unwrap();
        assert_eq!((ok.amount, ok.source.as_str(), ok.category.as_str(), ok.notes.as_str()), (Cents(150_000), "Client", "Down", ""));
        assert_eq!(validate_income(&income("100+50")).unwrap().amount, Cents(15_000), "an expression is exact centavos");
        let blank = validate_income(&IncomeInput { source: String::new(), ..income("1") }).unwrap();
        assert_eq!(blank.source, "", "a blank source is allowed");
        let fields = |i: IncomeInput| validate_income(&i).unwrap_err().keys().cloned().collect::<Vec<_>>();
        assert_eq!(fields(IncomeInput { date: None, ..income("1") }), vec!["date"]);
        assert_eq!(fields(income("0")), vec!["amount"]);
        assert_eq!(fields(income("")), vec!["amount"]);
        assert_eq!(fields(income("-5")), vec!["amount"], "negative is refused, not clamped");
        assert_eq!(fields(income("abc")), vec!["amount"]);
        assert_eq!(fields(IncomeInput { source: "x".repeat(201), ..income("1") }), vec!["source"]);
        assert_eq!(fields(IncomeInput { category: "x".repeat(61), ..income("1") }), vec!["category"]);
        assert_eq!(fields(IncomeInput { notes: "x".repeat(2001), ..income("1") }), vec!["notes"]);
        assert_eq!(validate_income(&IncomeInput { date: None, ..income("0") }).unwrap_err().len(), 2, "every refusal at once");
    }
}
