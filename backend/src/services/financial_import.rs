//! BMP V3.3 backup importer (`backend import-financial <file> [--commit] [--approved-sha256 <hex>]`,
//! and `POST /api/financial/import`).
//!
//! `parse` is pure: it reads the file into a `Plan` (typed rows, review items, the exact text of
//! every record) without a database. `import_in` applies a plan in one transaction, the same code
//! path for a dry run (rolled back) and a commit.
//!
//! Rules (D-75, spec 13A):
//! - only `version == "3.3"`; anything else is refused before a byte is read further;
//! - additive: nothing is deleted or replaced. A record already imported with the same text is
//!   unchanged; one with the same id and other text raises `SourceMismatch` and is not overwritten;
//! - never invented: an unreadable amount, date or flag stays NULL with a review item, and the
//!   record's exact text is archived (sealed) in `bmp_raw_records` either way;
//! - money never touches a float except a legacy JSON number, which is turned into its decimal
//!   text at once (`Cents::from_legacy_number_rounded`);
//! - the full-payment flag is unknown in V3.3, so imported purchases keep it NULL and totals follow
//!   V3.3's own formula (`shared::money::Purchase::payment`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use anyhow::{anyhow, bail, ensure, Result};
use base64::Engine as _;
use chrono::{DateTime, FixedOffset, NaiveDate, TimeZone, Utc};
use sea_orm::{ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend, Statement, TransactionTrait};
use serde_json::{json, value::RawValue, Map, Value};
use sha2::{Digest, Sha256};
use shared::financial::{known_keys, TotalsReply, BOQ_CATEGORIES, EXPORT_KEYS, FIELDS, REVIEW_KINDS};
use shared::money::{self, BoqLine, Cents, Charge, ProjectStatus, Purchase, PurchaseLine, Qty, Stage, Totals};
use uuid::Uuid;

use crate::services::residential_import::{coverage, parse_date, parse_timestamp};
use crate::services::vault;

/// V3.3 exports whose hash is registered in `SOURCE_REGISTER.md`. None yet: the real backup has not
/// been supplied (D-04), so a commit needs `--approved-sha256 <the file's own hash>`.
pub const REGISTERED_SHA256: &[&str] = &[];

pub struct Options {
    pub commit: bool,
    pub approved_sha256: Option<String>,
    /// Where attachment bytes are stored (`<dir>/financial/<sha256>`; not under a served folder).
    /// `None` keeps the metadata only; the bytes stay in the sealed raw archive.
    pub upload_dir: Option<PathBuf>,
    pub actor: Option<Uuid>,
}

const PROJECTS: &str = "projects";
const BOQ: &str = "boq_items";
const PURCHASES: &str = "purchases";
const INCOMES: &str = "incomes";
const AUDIT: &str = "audit_logs";
const COLLECTIONS: [&str; 5] = [PROJECTS, BOQ, PURCHASES, INCOMES, AUDIT];

// ---- the plan (pure) ----

/// A date that may not have been readable: the raw text is kept when it wasn't.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Day {
    pub date: Option<NaiveDate>,
    pub raw: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stamp {
    pub at: Option<DateTime<Utc>>,
    pub raw: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Att {
    pub ordinal: usize,
    pub mime: String,
    pub sha256: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct PProject {
    pub src: String,
    pub name: String,
    pub client: Option<String>,
    pub scope: Option<String>,
    pub start: Day,
    pub status: Option<ProjectStatus>,
    pub audited_at: Stamp,
    pub closed_at: Stamp,
    pub audited_by: Option<String>,
    pub return_ref: Option<String>,
    pub closeout_notes: Option<String>,
    pub returned: Option<Cents>,
    pub created: Stamp,
}

#[derive(Debug, Clone)]
pub struct PBoq {
    pub src: String,
    pub project: String,
    pub name: String,
    pub category: Option<String>,
    pub quantity: Option<Qty>,
    pub unit: Option<String>,
    pub est_unit: Option<Cents>,
    pub est_total: Option<Cents>,
    pub sort: Option<i32>,
    pub created: Stamp,
}

#[derive(Debug, Clone)]
pub struct PCharge {
    pub src: String,
    pub date: Day,
    pub description: String,
    pub amount: Cents,
    pub paid: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct PBatch {
    pub src: String,
    pub quantity: Qty,
    pub unit: Option<String>,
    pub date: Day,
    pub received: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct PPurchase {
    pub src: String,
    pub project: String,
    pub boq: Vec<String>,
    pub name: String,
    pub supplier: Option<String>,
    pub stage: Option<Stage>,
    pub delivery: Day,
    pub down_date: Day,
    pub full_date: Day,
    pub money: Purchase,
    pub charges: Vec<PCharge>,
    pub batches: Vec<PBatch>,
    pub attachments: Vec<Att>,
    pub created: Stamp,
}

#[derive(Debug, Clone)]
pub struct PIncome {
    pub src: String,
    pub project: String,
    pub amount: Option<Cents>,
    pub date: Day,
    pub source: Option<String>,
    pub category: Option<String>,
    pub notes: Option<String>,
    pub original_id: Option<String>,
    pub attachments: Vec<Att>,
    pub created: Stamp,
}

#[derive(Debug, Clone)]
pub struct PAudit {
    pub src: String,
    pub at: DateTime<Utc>,
    pub project: Option<String>,
    pub entity_type: String,
    pub entity: Option<String>,
    pub action: String,
    pub summary: Option<String>,
    pub diff: Option<Value>,
    pub actor: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Typed {
    Project(PProject),
    Boq(PBoq),
    Purchase(PPurchase),
    Income(PIncome),
    Audit(PAudit),
}

/// One record of the file: its exact text, and what it became (nothing, when it was quarantined).
#[derive(Debug, Clone)]
pub struct Rec {
    pub collection: &'static str,
    pub key: String,
    pub ordinal: usize,
    pub text: String,
    pub sha256: String,
    pub typed: Option<Typed>,
}

type Reviews = BTreeMap<(String, String, String), Vec<String>>;

#[derive(Debug, Default)]
pub struct Plan {
    pub scope: Option<String>,
    pub records: Vec<Rec>,
    /// (kind, collection, record key) to what was found.
    pub reviews: Reviews,
    pub coverage: Value,
}

impl Plan {
    #[cfg(test)]
    pub fn has(&self, kind: &str, collection: &str, key: &str) -> bool {
        self.reviews.contains_key(&(kind.into(), collection.into(), key.into()))
    }

    fn typed<'a, T: 'a>(&'a self, pick: impl Fn(&'a Typed) -> Option<&'a T> + 'a) -> impl Iterator<Item = &'a T> + 'a {
        self.records.iter().filter_map(move |r| r.typed.as_ref().and_then(&pick))
    }

    pub fn projects(&self) -> impl Iterator<Item = &PProject> {
        self.typed(|t| if let Typed::Project(p) = t { Some(p) } else { None })
    }
    pub fn boq(&self) -> impl Iterator<Item = &PBoq> {
        self.typed(|t| if let Typed::Boq(p) = t { Some(p) } else { None })
    }
    pub fn purchases(&self) -> impl Iterator<Item = &PPurchase> {
        self.typed(|t| if let Typed::Purchase(p) = t { Some(p) } else { None })
    }
    pub fn incomes(&self) -> impl Iterator<Item = &PIncome> {
        self.typed(|t| if let Typed::Income(p) = t { Some(p) } else { None })
    }

    /// A project's totals through the engine (the same function the API uses).
    pub fn totals(&self, project: &str) -> Result<Totals, money::MoneyError> {
        let boq: Vec<BoqLine> = self
            .boq()
            .filter(|b| b.project == project)
            .map(|b| BoqLine { id: b.src.clone(), name: b.name.clone(), quantity: b.quantity, est_unit: b.est_unit, est_total: b.est_total })
            .collect();
        let purchases: Vec<PurchaseLine> =
            self.purchases().filter(|p| p.project == project).map(|p| PurchaseLine { id: p.src.clone(), name: p.name.clone(), money: p.money.clone() }).collect();
        let incomes: Vec<Cents> = self.incomes().filter(|i| i.project == project).map(|i| i.amount.unwrap_or_default()).collect();
        money::totals(&boq, &purchases, &incomes)
    }
}

/// Returns (actual hash, whether the approved-hash override was needed). A dry run needs no approval.
pub fn check_hash(bytes: &[u8], approved: Option<&str>, commit: bool) -> Result<(String, bool)> {
    let sha = format!("{:x}", Sha256::digest(bytes));
    if REGISTERED_SHA256.contains(&sha.as_str()) {
        return Ok((sha, false));
    }
    match approved {
        Some(a) if a.trim().eq_ignore_ascii_case(&sha) => Ok((sha, true)),
        _ if !commit => Ok((sha, false)),
        _ => bail!("refused: this file's SHA-256 is {sha} and no export with that hash is registered (SOURCE_REGISTER.md). To import it anyway pass --approved-sha256 {sha} (nothing was written)"),
    }
}

fn check_version(top: &Map<String, Value>) -> Result<()> {
    match top.get("version") {
        Some(Value::String(v)) if v == "3.3" => Ok(()),
        Some(other) => bail!(
            "refused: this is BMP backup version {}; only 3.3 is accepted. Export it again from BMP V3.3 (nothing was written)",
            match other {
                Value::String(s) => s.clone(),
                o => o.to_string(),
            }
        ),
        None => bail!("refused: no version in the file; BMP V1 and V2 backups are not accepted, only 3.3 (nothing was written)"),
    }
}

/// Date-only values are Asia/Manila days (UTC+8, no daylight saving).
pub(crate) fn manila_midnight(d: NaiveDate) -> Option<DateTime<Utc>> {
    let manila = FixedOffset::east_opt(8 * 3600)?;
    manila.from_local_datetime(&d.and_hms_opt(0, 0, 0)?).single().map(|t| t.with_timezone(&Utc))
}

fn manila_day(t: DateTime<Utc>) -> Option<NaiveDate> {
    Some(t.with_timezone(&FixedOffset::east_opt(8 * 3600)?).date_naive())
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Collects the review items of one record while its fields are read.
struct Cx<'a> {
    reviews: &'a mut Reviews,
    coll: &'static str,
    key: String,
}

impl Cx<'_> {
    fn note(&mut self, kind: &'static str, detail: impl Into<String>) {
        debug_assert!(REVIEW_KINDS.contains(&kind), "{kind} is not a review kind");
        self.reviews.entry((kind.into(), self.coll.into(), self.key.clone())).or_default().push(detail.into());
    }

    fn text(&mut self, v: &Value, k: &str) -> Option<String> {
        match v.get(k) {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
            Some(_) => {
                self.note("BadType", format!("{k} is not text"));
                None
            }
        }
    }

    fn flag(&mut self, v: &Value, k: &str) -> Option<bool> {
        match v.get(k) {
            None | Some(Value::Null) => None,
            Some(Value::Bool(b)) => Some(*b),
            Some(_) => {
                self.note("BadType", format!("{k} is not true or false"));
                None
            }
        }
    }

    fn int(&mut self, v: &Value, k: &str) -> Option<i32> {
        match v.get(k) {
            None | Some(Value::Null) => None,
            Some(n) => match n.as_i64().and_then(|n| i32::try_from(n).ok()) {
                Some(n) => Some(n),
                None => {
                    self.note("BadType", format!("{k} is not a whole number"));
                    None
                }
            },
        }
    }

    /// The text a number or a string amount was written as (a legacy JSON number's shortest decimal form).
    fn amount_text(v: &Value) -> Option<String> {
        match v {
            Value::Number(n) => Some(n.to_string()),
            Value::String(s) => Some(s.clone()).filter(|s| !s.trim().is_empty()),
            _ => None,
        }
    }

    fn cents(&mut self, v: &Value, k: &str) -> Option<Cents> {
        let field = v.get(k).filter(|f| !f.is_null())?;
        let Some(text) = Cx::amount_text(field) else {
            if !matches!(field, Value::String(_)) {
                self.note("BadType", format!("{k} is not an amount"));
            }
            return None;
        };
        let parsed = match field {
            Value::Number(n) => n.as_f64().ok_or(money::MoneyError::Invalid).and_then(Cents::from_legacy_number_rounded),
            _ => Cents::parse_rounded(&text),
        };
        match parsed {
            Ok((c, rounded)) => {
                if rounded {
                    self.note("RoundedAmount", format!("{k} {text} was rounded to {c} (half away from zero)"));
                }
                Some(c)
            }
            Err(e) => {
                self.note("BadAmount", format!("{k} {text:?}: {e}"));
                None
            }
        }
    }

    fn qty(&mut self, v: &Value, k: &str) -> Option<Qty> {
        let field = v.get(k).filter(|f| !f.is_null())?;
        let Some(text) = Cx::amount_text(field) else {
            if !matches!(field, Value::String(_)) {
                self.note("BadType", format!("{k} is not a quantity"));
            }
            return None;
        };
        let parsed = match field {
            Value::Number(n) => n.as_f64().ok_or(money::MoneyError::Invalid).and_then(Qty::from_legacy_number),
            _ => Qty::parse_rounded(&text),
        };
        match parsed {
            Ok((q, _)) if !q.is_positive() => {
                self.note("BadQuantity", format!("{k} {text} is not above zero"));
                None
            }
            Ok((q, rounded)) => {
                if rounded {
                    self.note("RoundedQuantity", format!("{k} {text} was rounded to {q} (4 decimals, half away from zero)"));
                }
                Some(q)
            }
            Err(e) => {
                self.note("BadQuantity", format!("{k} {text:?}: {e}"));
                None
            }
        }
    }

    fn day(&mut self, v: &Value, k: &str) -> Day {
        let field = match v.get(k) {
            None | Some(Value::Null) => return Day::default(),
            Some(f) => f,
        };
        let Some(text) = field.as_str().map(str::trim) else {
            self.note("BadDate", format!("{k} is not a date: {field}"));
            return Day { date: None, raw: Some(field.to_string()) };
        };
        if text.is_empty() {
            return Day::default();
        }
        match parse_date(text).or_else(|| parse_timestamp(text).and_then(manila_day)) {
            Some(d) => Day { date: Some(d), raw: None },
            None => {
                self.note("BadDate", format!("{k} {text:?} cannot be read as a date; the text is kept"));
                Day { date: None, raw: Some(text.to_string()) }
            }
        }
    }

    fn stamp(&mut self, v: &Value, k: &str) -> Stamp {
        let field = match v.get(k) {
            None | Some(Value::Null) => return Stamp::default(),
            Some(f) => f,
        };
        let parsed = match field {
            Value::Number(n) => n.as_i64().or_else(|| n.as_f64().filter(|f| f.is_finite()).map(|f| f as i64)).and_then(DateTime::from_timestamp_millis),
            Value::String(s) if s.trim().is_empty() => return Stamp::default(),
            Value::String(s) => parse_timestamp(s).or_else(|| parse_date(s).and_then(manila_midnight)),
            _ => None,
        };
        match parsed {
            Some(at) => Stamp { at: Some(at), raw: None },
            None => {
                let raw = match field {
                    Value::String(s) => s.clone(),
                    o => o.to_string(),
                };
                self.note("BadDate", format!("{k} {raw:?} cannot be read as a time; the text is kept"));
                Stamp { at: None, raw: Some(raw) }
            }
        }
    }

    /// Keys V3.3 doesn't name for this kind of record.
    fn unknown(&mut self, v: &Value, entity: &str) {
        let known = known_keys(entity);
        let extra: Vec<&str> = v.as_object().into_iter().flat_map(|o| o.keys()).map(String::as_str).filter(|k| !known.contains(k)).collect();
        if !extra.is_empty() {
            self.note("UnknownKey", format!("keys V3.3 does not name: {}", extra.join(", ")));
        }
    }
}

/// `data:<mime>;base64,<payload>` to its bytes.
fn data_url(s: &str) -> Option<(String, Vec<u8>)> {
    let (head, payload) = s.strip_prefix("data:")?.split_once(',')?;
    let mime = head.strip_suffix(";base64")?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(payload.trim()).ok()?;
    Some((if mime.is_empty() { "application/octet-stream".into() } else { mime.to_string() }, bytes))
}

/// Receipts are JPEG, PNG or WebP pictures or PDFs, and the bytes must really be what the label claims
/// (as `media::save_data_url` checks photos), so a file can't plant a page or a script among the receipts.
fn real_kind(mime: &str, bytes: &[u8]) -> bool {
    use image::ImageFormat as F;
    match (mime, image::guess_format(bytes).ok()) {
        ("image/jpeg", Some(F::Jpeg)) | ("image/png", Some(F::Png)) | ("image/webp", Some(F::WebP)) => true,
        ("application/pdf", _) => bytes.starts_with(b"%PDF-"),
        _ => false,
    }
}

fn attachments(cx: &mut Cx, v: &Value) -> Vec<Att> {
    let mut out = vec![];
    for (i, a) in v.get("attachments").and_then(Value::as_array).into_iter().flatten().enumerate() {
        match a.as_str().and_then(data_url) {
            Some((mime, bytes)) if real_kind(&mime, &bytes) => out.push(Att { ordinal: i, mime, sha256: digest(&bytes), bytes }),
            Some((mime, _)) => {
                let label: String = mime.chars().take(40).collect();
                cx.note("BadAttachment", format!("attachment {} is labelled {label} but isn't a JPEG, PNG or WebP picture or a PDF of that kind; it stays in the raw archive only", i + 1));
            }
            None => cx.note("BadAttachment", format!("attachment {} is not a base64 data URL; it stays in the raw archive only", i + 1)),
        }
    }
    out
}

struct Reader {
    top: BTreeMap<String, Box<RawValue>>,
}

fn id_of(v: &Value) -> Option<String> {
    v.get("id").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

/// Reads the file into a plan. Refuses anything that is not a V3.3 backup, before reading further.
pub fn parse(bytes: &[u8]) -> Result<Plan> {
    let top: BTreeMap<String, Box<RawValue>> =
        serde_json::from_slice(bytes).map_err(|_| anyhow!("refused: this is not a BMP V3.3 backup (a JSON object with a version); nothing was written"))?;
    let head: Map<String, Value> = top.iter().filter(|(k, _)| k.as_str() == "version").filter_map(|(k, r)| Some((k.clone(), serde_json::from_str(r.get()).ok()?))).collect();
    check_version(&head)?;
    let rd = Reader { top };
    let scope = rd.top.get("scope").and_then(|r| serde_json::from_str::<Value>(r.get()).ok()).and_then(|v| v.as_str().map(String::from));
    let mut plan = Plan { scope, ..Default::default() };
    let mut reviews = Reviews::new();
    let mut records: Vec<Rec> = vec![];

    for name in rd.top.keys().filter(|k| !EXPORT_KEYS.contains(&k.as_str())) {
        reviews.entry(("UnknownCollection".into(), "$".into(), name.clone())).or_default().push("a top-level key V3.3 does not name; kept nowhere but the file".into());
    }
    // Raw text and value of every record, per collection, in file order.
    let mut raw: BTreeMap<&'static str, Vec<(String, Value)>> = BTreeMap::new();
    for coll in COLLECTIONS {
        let Some(r) = rd.top.get(coll) else { continue };
        let items: Vec<Box<RawValue>> = serde_json::from_str(r.get()).map_err(|_| anyhow!("refused: {coll} is not a list (nothing was written)"))?;
        raw.insert(coll, items.into_iter().map(|i| Ok((i.get().to_string(), serde_json::from_str::<Value>(i.get())?))).collect::<Result<_>>()?);
    }

    let mut seen: HashSet<(&'static str, String)> = HashSet::new();
    let (mut project_ids, mut boq_project): (HashSet<String>, HashMap<String, String>) = (HashSet::new(), HashMap::new());
    let (mut charges, mut batches): (Vec<Value>, Vec<Value>) = (vec![], vec![]);
    let mut by_entity: BTreeMap<&str, Vec<Value>> = BTreeMap::new();

    for coll in COLLECTIONS {
        for (ordinal, (text, v)) in raw.get(coll).cloned().unwrap_or_default().into_iter().enumerate() {
            let id = id_of(&v);
            let key = id.clone().unwrap_or_else(|| format!("#{}", ordinal + 1));
            let mut cx = Cx { reviews: &mut reviews, coll, key: key.clone() };
            let entity = match coll {
                PROJECTS => "project",
                BOQ => "boq",
                PURCHASES => "purchase",
                INCOMES => "income",
                _ => "audit",
            };
            by_entity.entry(entity).or_default().push(v.clone());
            let typed = (|| {
                if !v.is_object() {
                    cx.note("BadType", "the record is not an object");
                    return None;
                }
                let Some(id) = id.clone() else {
                    cx.note(if coll == AUDIT { "BadAuditRow" } else { "BadType" }, "the record has no id");
                    return None;
                };
                if !seen.insert((coll, id.clone())) {
                    cx.note("Duplicate", format!("{coll} holds this id more than once; the first one is the record, this text is kept raw"));
                    return None;
                }
                cx.unknown(&v, entity);
                match coll {
                    PROJECTS => read_project(&mut cx, &v, id).inspect(|p| {
                        project_ids.insert(p.src.clone());
                    }).map(Typed::Project),
                    BOQ => read_boq(&mut cx, &v, id, &project_ids).inspect(|b| {
                        boq_project.insert(b.src.clone(), b.project.clone());
                    }).map(Typed::Boq),
                    PURCHASES => read_purchase(&mut cx, &v, id, &project_ids, &boq_project, &mut charges, &mut batches).map(Typed::Purchase),
                    INCOMES => read_income(&mut cx, &v, id, &project_ids).map(Typed::Income),
                    _ => read_audit(&mut cx, &v, id).map(Typed::Audit),
                }
            })();
            records.push(Rec { collection: coll, key, ordinal, sha256: digest(text.as_bytes()), text, typed });
        }
    }
    by_entity.insert("charge", charges);
    by_entity.insert("batch", batches);

    let mapping: Vec<Value> = FIELDS
        .iter()
        .map(|f| {
            let records: Vec<&Value> = by_entity.get(f.entity).map(|v| v.iter().collect()).unwrap_or_default();
            let n = |pred: fn(Option<&Value>) -> bool| records.iter().filter(|r| pred(r.get(f.key))).count();
            json!({
                "row": f.row, "entity": f.entity, "key": f.key, "destination": format!("{:?}", f.dest),
                "present": n(|v| v.is_some_and(|v| !v.is_null())), "null": n(|v| v.is_some_and(Value::is_null)), "absent": n(|v| v.is_none()),
            })
        })
        .collect();
    let per_entity: Map<String, Value> = ["project", "boq", "purchase", "charge", "batch", "income", "audit"]
        .iter()
        .map(|e| {
            let records: Vec<&Value> = by_entity.get(e).map(|v| v.iter().collect()).unwrap_or_default();
            (e.to_string(), coverage(&records, &known_keys(e)))
        })
        .collect();
    plan.coverage = json!({ "fields": mapping, "unknown_by_entity": per_entity });
    plan.records = records;
    plan.reviews = reviews;
    Ok(plan)
}

fn read_project(cx: &mut Cx, v: &Value, src: String) -> Option<PProject> {
    let Some(name) = cx.text(v, "name") else {
        cx.note("BadType", "a project needs a name");
        return None;
    };
    let status = cx.text(v, "status");
    let status = status.as_deref().and_then(|s| {
        let parsed = ProjectStatus::parse(s);
        if parsed.is_none() {
            cx.note("BadType", format!("status {s:?} is not active, audited or completed"));
        }
        parsed
    });
    Some(PProject {
        src,
        name,
        client: cx.text(v, "client"),
        scope: cx.text(v, "scope"),
        start: cx.day(v, "startDate"),
        status,
        audited_at: cx.stamp(v, "auditedAt"),
        closed_at: cx.stamp(v, "closedAt"),
        audited_by: cx.text(v, "auditedBy"),
        return_ref: cx.text(v, "returnRef"),
        closeout_notes: cx.text(v, "closeoutNotes"),
        returned: cx.cents(v, "returnedAmount"),
        created: cx.stamp(v, "createdAt"),
    })
}

fn read_boq(cx: &mut Cx, v: &Value, src: String, projects: &HashSet<String>) -> Option<PBoq> {
    let project = cx.text(v, "projectId").filter(|p| projects.contains(p));
    let Some(project) = project else {
        cx.note("BrokenReference", format!("projectId {} is not a project in this file", v.get("projectId").unwrap_or(&Value::Null)));
        return None;
    };
    let Some(name) = cx.text(v, "itemName") else {
        cx.note("BadType", "a BOQ item needs an itemName");
        return None;
    };
    let category = cx.text(v, "category").filter(|c| {
        let ok = BOQ_CATEGORIES.contains(&c.as_str());
        if !ok {
            cx.note("BadCategory", format!("category {c:?} is not one of V3.3's two"));
        }
        ok
    });
    let (quantity, est_unit, est_total) = (cx.qty(v, "quantity"), cx.cents(v, "estUnitPrice"), cx.cents(v, "estTotalPrice"));
    if let (Some(q), Some(u), Some(t)) = (quantity, est_unit, est_total) {
        if u.mul_qty(q) != Ok(t) {
            cx.note("EstimateMismatch", format!("stored total {t} is not quantity {q} x unit price {u} (kept as stored)"));
        }
    }
    Some(PBoq { src, project, name, category, quantity, unit: cx.text(v, "unit"), est_unit, est_total, sort: cx.int(v, "sortOrder"), created: cx.stamp(v, "createdAt") })
}

#[allow(clippy::too_many_arguments)]
fn read_purchase(
    cx: &mut Cx,
    v: &Value,
    src: String,
    projects: &HashSet<String>,
    boq_project: &HashMap<String, String>,
    charge_records: &mut Vec<Value>,
    batch_records: &mut Vec<Value>,
) -> Option<PPurchase> {
    let project = cx.text(v, "projectId").filter(|p| projects.contains(p));
    let Some(project) = project else {
        cx.note("BrokenReference", format!("projectId {} is not a project in this file", v.get("projectId").unwrap_or(&Value::Null)));
        return None;
    };
    let Some(name) = cx.text(v, "itemName") else {
        cx.note("BadType", "a purchase needs an itemName");
        return None;
    };
    let stage = cx.text(v, "stage").and_then(|s| {
        let parsed = Stage::parse(&s);
        if parsed.is_none() {
            cx.note("BadStage", format!("stage {s:?} is not quote, deposit, delivered or paid"));
        }
        parsed
    });
    // boqItemIds, and the single boqItemId an older record may carry.
    let mut wanted: Vec<String> = v.get("boqItemIds").and_then(Value::as_array).into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
    if let Some(one) = cx.text(v, "boqItemId") {
        wanted.push(one);
    }
    let (mut boq, mut broken) = (vec![], vec![]);
    for id in wanted {
        if boq_project.get(&id) == Some(&project) {
            if !boq.contains(&id) {
                boq.push(id);
            }
        } else {
            broken.push(id);
        }
    }
    if !broken.is_empty() {
        cx.note("BrokenReference", format!("BOQ items not in this project of the file: {}; the links are not made", broken.join(", ")));
    }

    let (actual, discount) = (cx.cents(v, "actualPrice"), cx.cents(v, "discount"));
    let (down, full) = (cx.cents(v, "downPayment"), cx.cents(v, "fullPayment"));
    let (delivery, down_date, full_date) = (cx.day(v, "deliveryDate"), cx.day(v, "downPaymentDate"), cx.day(v, "fullPaymentDate"));
    for (what, amount, day) in [("down payment", down, &down_date), ("full payment", full, &full_date)] {
        if amount.is_some_and(|a| a.0 > 0) && day.date.is_none() && day.raw.is_none() {
            cx.note("UndatedPayment", format!("the {what} has no date; it stays undated"));
        }
    }

    let mut charges = vec![];
    for (i, c) in v.get("otherCharges").and_then(Value::as_array).into_iter().flatten().enumerate() {
        let csrc = id_of(c).unwrap_or_else(|| format!("#{}", i + 1));
        charge_records.push(c.clone());
        if !c.is_object() {
            cx.note("BadType", format!("charge {csrc} is not an object"));
            continue;
        }
        cx.unknown_in(c, "charge", &src, &csrc);
        let amount = cx.cents(c, "amount").filter(|a| a.0 > 0);
        let description = cx.text(c, "description");
        let (Some(amount), Some(description)) = (amount, description) else {
            cx.note("BadAmount", format!("charge {csrc} needs a description and an amount above zero; it is not imported"));
            continue;
        };
        let paid = cx.flag(c, "paid");
        if paid.is_none() {
            cx.note("MissingFlag", format!("charge {csrc} has no paid flag; V3.3 counts it as paid, and so do the totals"));
        }
        charges.push(PCharge { src: csrc, date: cx.day(c, "date"), description, amount, paid });
    }

    let mut parsed_batches = vec![];
    for (i, b) in v.get("batches").and_then(Value::as_array).into_iter().flatten().enumerate() {
        let bsrc = id_of(b).unwrap_or_else(|| format!("#{}", i + 1));
        batch_records.push(b.clone());
        if !b.is_object() {
            cx.note("BadType", format!("batch {bsrc} is not an object"));
            continue;
        }
        cx.unknown_in(b, "batch", &src, &bsrc);
        let Some(quantity) = cx.qty(b, "quantity") else {
            cx.note("BadQuantity", format!("batch {bsrc} has no usable quantity; it is not imported"));
            continue;
        };
        parsed_batches.push(PBatch { src: bsrc, quantity, unit: cx.text(b, "unit"), date: cx.day(b, "deliveryDate"), received: cx.flag(b, "received") });
    }

    let money = Purchase { actual, discount, down, full, full_includes_charges: None, charges: charges.iter().map(|c| Charge { amount: c.amount, paid: c.paid }).collect() };
    if money.full_payment_is_ambiguous() {
        let inside = money.payment().map(|p| p.charges_in_full).unwrap_or(false);
        cx.note(
            "AmbiguousFullPayment",
            format!(
                "V3.3 does not record whether the full payment already includes the paid charges; its own rule reads it as {}, so the paid total follows that",
                if inside { "included" } else { "not included" }
            ),
        );
    }
    if let (Ok(paid), Ok(eff)) = (money.paid(), money.effective_price()) {
        if paid > eff {
            cx.note("Overpaid", format!("paid {paid} is more than the effective price {eff}"));
        }
    }
    let attachments = attachments(cx, v);
    Some(PPurchase { src, project, boq, name, supplier: cx.text(v, "supplier"), stage, delivery, down_date, full_date, money, charges, batches: parsed_batches, attachments, created: cx.stamp(v, "createdAt") })
}

impl Cx<'_> {
    /// Unknown keys of a nested record (a charge or a batch), reported on the purchase's key.
    fn unknown_in(&mut self, v: &Value, entity: &str, purchase: &str, child: &str) {
        let known = known_keys(entity);
        let extra: Vec<&str> = v.as_object().into_iter().flat_map(|o| o.keys()).map(String::as_str).filter(|k| !known.contains(k)).collect();
        if !extra.is_empty() {
            self.note("UnknownKey", format!("{entity} {child} of {purchase} has keys V3.3 does not name: {}", extra.join(", ")));
        }
    }
}

fn read_income(cx: &mut Cx, v: &Value, src: String, projects: &HashSet<String>) -> Option<PIncome> {
    let project = cx.text(v, "projectId").filter(|p| projects.contains(p));
    let Some(project) = project else {
        cx.note("BrokenReference", format!("projectId {} is not a project in this file", v.get("projectId").unwrap_or(&Value::Null)));
        return None;
    };
    Some(PIncome {
        src,
        project,
        amount: cx.cents(v, "amount"),
        date: cx.day(v, "date"),
        source: cx.text(v, "source"),
        category: cx.text(v, "category"),
        notes: cx.text(v, "notes"),
        original_id: cx.text(v, "originalId"),
        attachments: attachments(cx, v),
        created: cx.stamp(v, "createdAt"),
    })
}

fn read_audit(cx: &mut Cx, v: &Value, src: String) -> Option<PAudit> {
    let at = cx.stamp(v, "timestamp").at;
    let (entity_type, action) = (cx.text(v, "entityType"), cx.text(v, "action"));
    let (Some(at), Some(entity_type), Some(action)) = (at, entity_type, action) else {
        cx.note("BadAuditRow", "an audit row needs a readable timestamp, entityType and action; it stays in the raw archive only");
        return None;
    };
    if !["project", "boq", "purchase", "income", "charge", "batch", "attachment"].contains(&entity_type.as_str()) || !["CREATE", "UPDATE", "DELETE"].contains(&action.as_str()) {
        cx.note("BadAuditRow", format!("entityType {entity_type:?} or action {action:?} is not one V3.3 writes"));
        return None;
    }
    Some(PAudit {
        src,
        at,
        project: cx.text(v, "projectId"),
        entity_type,
        entity: cx.text(v, "entityId"),
        action,
        summary: cx.text(v, "summary"),
        diff: v.get("diff").filter(|d| !d.is_null()).cloned(),
        actor: cx.text(v, "actor"),
    })
}

// ---- applying a plan ----

fn stmt(sql: &str, values: Vec<sea_orm::Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Postgres, sql, values)
}

fn seal_text(t: &Option<String>) -> Result<Option<Value>> {
    t.as_ref().map(|t| Ok(vault::seal(&Value::String(t.clone()))?)).transpose()
}

fn seal_json(v: &Option<Value>) -> Result<Option<Value>> {
    v.as_ref().map(|v| Ok(vault::seal(v)?)).transpose()
}

#[derive(Default)]
struct Maps {
    projects: HashMap<String, Uuid>,
    boq: HashMap<String, Uuid>,
    purchases: HashMap<String, Uuid>,
    incomes: HashMap<String, Uuid>,
}

struct Applier<'a> {
    txn: &'a DatabaseTransaction,
    opts: &'a Options,
    batch: Uuid,
    m: Maps,
    /// table to [inserted, unchanged, a different record already there]
    tables: BTreeMap<&'static str, [u64; 3]>,
    raw: [u64; 2],
    counts: BTreeMap<&'static str, [u64; 4]>,
    new_reviews: BTreeMap<String, [u64; 2]>,
}

impl Applier<'_> {
    fn t(&mut self, table: &'static str, i: usize) {
        self.tables.entry(table).or_default()[i] += 1;
    }

    async fn id(&self, sql: &str, params: Vec<sea_orm::Value>) -> Result<Option<Uuid>> {
        Ok(self.txn.query_one(stmt(sql, params)).await?.map(|r| r.try_get("", "id")).transpose()?)
    }

    async fn insert(&self, sql: &str, params: Vec<sea_orm::Value>) -> Result<Uuid> {
        self.id(sql, params).await?.ok_or_else(|| anyhow!("an insert returned no row"))
    }

    async fn review(&mut self, kind: &str, coll: &str, key: &str, detail: &str) -> Result<()> {
        let n = self
            .txn
            .execute(stmt(
                "INSERT INTO bmp_review_items (batch_id, kind, collection, source_key, detail) VALUES ($1,$2,$3,$4,$5) ON CONFLICT (kind, collection, source_key) DO NOTHING",
                vec![self.batch.into(), kind.into(), coll.into(), key.into(), detail.into()],
            ))
            .await?
            .rows_affected();
        let e = self.new_reviews.entry(kind.into()).or_default();
        e[0] += 1;
        e[1] += n;
        Ok(())
    }

    /// The hashes this record's text has had in earlier imports.
    async fn known(&self, rec: &Rec) -> Result<Vec<String>> {
        let rows = self
            .txn
            .query_all(stmt("SELECT raw_sha256 FROM bmp_raw_records WHERE collection = $1 AND source_key = $2", vec![rec.collection.into(), rec.key.clone().into()]))
            .await?;
        rows.iter().map(|r| Ok(r.try_get("", "raw_sha256")?)).collect()
    }

    async fn archive(&mut self, rec: &Rec) -> Result<()> {
        let sealed = vault::seal(&Value::String(rec.text.clone()))?;
        let fresh: bool = self
            .txn
            .query_one(stmt(
                "INSERT INTO bmp_raw_records (first_batch_id, last_batch_id, collection, source_key, ordinal, raw_sha256, raw_sealed) VALUES ($1,$1,$2,$3,$4,$5,$6) \
                 ON CONFLICT (collection, source_key, raw_sha256) DO UPDATE SET last_batch_id = EXCLUDED.last_batch_id RETURNING (xmax = 0) AS fresh",
                vec![self.batch.into(), rec.collection.into(), rec.key.clone().into(), (rec.ordinal as i32).into(), rec.sha256.clone().into(), sealed.into()],
            ))
            .await?
            .map(|r| r.try_get("", "fresh"))
            .transpose()?
            .unwrap_or(false);
        self.raw[usize::from(!fresh)] += 1;
        Ok(())
    }

    /// An existing typed row: unchanged when the text is the same, otherwise a review item and no overwrite.
    async fn settle(&mut self, rec: &Rec, table: &'static str, known: &[String]) -> Result<()> {
        if known.is_empty() || known.contains(&rec.sha256) {
            self.t(table, 1);
            self.counts.entry(rec.collection).or_default()[2] += 1;
        } else {
            self.t(table, 2);
            self.counts.entry(rec.collection).or_default()[3] += 1;
            self.review("SourceMismatch", rec.collection, &rec.key, "an earlier import holds a different record with this id; the earlier one was kept and nothing was overwritten").await?;
        }
        Ok(())
    }

    async fn project(&mut self, rec: &Rec, p: &PProject, known: &[String]) -> Result<()> {
        let existing = self.id("SELECT id FROM bmp_projects WHERE origin = 'import' AND source_id = $1", vec![p.src.clone().into()]).await?;
        let id = match existing {
            Some(id) => {
                self.settle(rec, "bmp_projects", known).await?;
                id
            }
            None => {
                let id = self
                    .insert(
                        "INSERT INTO bmp_projects (source_id, origin, name, client_sealed, scope, start_date, start_date_raw, status, audited_at, audited_at_raw, closed_at, closed_at_raw, \
                         audited_by_sealed, return_ref_sealed, closeout_notes_sealed, returned_cents, source_created_at, source_created_at_raw, created_by) \
                         VALUES ($1,'import',$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18) RETURNING id",
                        vec![
                            p.src.clone().into(), p.name.clone().into(), seal_text(&p.client)?.into(), p.scope.clone().into(), p.start.date.into(), p.start.raw.clone().into(),
                            p.status.map(|s| s.as_str().to_string()).into(), p.audited_at.at.into(), p.audited_at.raw.clone().into(), p.closed_at.at.into(), p.closed_at.raw.clone().into(),
                            seal_text(&p.audited_by)?.into(), seal_text(&p.return_ref)?.into(), seal_text(&p.closeout_notes)?.into(), p.returned.map(|c| c.0).into(),
                            p.created.at.into(), p.created.raw.clone().into(), self.opts.actor.into(),
                        ],
                    )
                    .await?;
                self.t("bmp_projects", 0);
                self.counts.entry(rec.collection).or_default()[1] += 1;
                id
            }
        };
        self.m.projects.insert(p.src.clone(), id);
        Ok(())
    }

    async fn boq(&mut self, rec: &Rec, b: &PBoq, known: &[String]) -> Result<()> {
        let existing = self.id("SELECT id FROM bmp_boq_items WHERE origin = 'import' AND source_id = $1", vec![b.src.clone().into()]).await?;
        let id = match existing {
            Some(id) => {
                self.settle(rec, "bmp_boq_items", known).await?;
                id
            }
            None => {
                let project = *self.m.projects.get(&b.project).ok_or_else(|| anyhow!("project {} was not applied", b.project))?;
                let id = self
                    .insert(
                        "INSERT INTO bmp_boq_items (source_id, origin, project_id, item_name, category, quantity_e4, unit, est_unit_cents, est_total_cents, sort_order, source_created_at, source_created_at_raw, created_by) \
                         VALUES ($1,'import',$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) RETURNING id",
                        vec![
                            b.src.clone().into(), project.into(), b.name.clone().into(), b.category.clone().into(), b.quantity.map(|q| q.0).into(), b.unit.clone().into(),
                            b.est_unit.map(|c| c.0).into(), b.est_total.map(|c| c.0).into(), b.sort.into(), b.created.at.into(), b.created.raw.clone().into(), self.opts.actor.into(),
                        ],
                    )
                    .await?;
                self.t("bmp_boq_items", 0);
                self.counts.entry(rec.collection).or_default()[1] += 1;
                id
            }
        };
        self.m.boq.insert(b.src.clone(), id);
        Ok(())
    }

    async fn store(&self, a: &Att) -> Result<bool> {
        let (true, Some(dir)) = (self.opts.commit, &self.opts.upload_dir) else { return Ok(false) };
        let dir = dir.join("financial");
        tokio::fs::create_dir_all(&dir).await?;
        let path = dir.join(&a.sha256);
        if !path.exists() {
            tokio::fs::write(path, &a.bytes).await?;
        }
        Ok(true)
    }

    async fn attachments(&mut self, owner: &'static str, owner_id: Uuid, project: Uuid, list: &[Att]) -> Result<()> {
        for a in list {
            let stored = self.store(a).await?;
            self.txn
                .execute(stmt(
                    "INSERT INTO bmp_attachments (origin, owner_type, owner_id, project_id, ordinal, file_name, content_type, size_bytes, sha256, stored, created_by) \
                     VALUES ('import',$1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
                    vec![
                        owner.into(), owner_id.into(), project.into(), (a.ordinal as i32).into(), format!("attachment-{}", a.ordinal + 1).into(), a.mime.clone().into(),
                        (a.bytes.len() as i64).into(), a.sha256.clone().into(), stored.into(), self.opts.actor.into(),
                    ],
                ))
                .await?;
            self.t("bmp_attachments", 0);
        }
        Ok(())
    }

    async fn purchase(&mut self, rec: &Rec, p: &PPurchase, known: &[String]) -> Result<()> {
        let existing = self.id("SELECT id FROM bmp_purchases WHERE origin = 'import' AND source_id = $1", vec![p.src.clone().into()]).await?;
        let id = match existing {
            Some(id) => {
                self.settle(rec, "bmp_purchases", known).await?;
                id
            }
            None => {
                let project = *self.m.projects.get(&p.project).ok_or_else(|| anyhow!("project {} was not applied", p.project))?;
                let m = &p.money;
                let id = self
                    .insert(
                        "INSERT INTO bmp_purchases (source_id, origin, project_id, item_name, supplier, actual_cents, discount_cents, stage, delivery_date, delivery_date_raw, down_cents, down_date, down_date_raw, \
                         full_cents, full_date, full_date_raw, full_includes_charges, source_created_at, source_created_at_raw, created_by) \
                         VALUES ($1,'import',$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,NULL,$16,$17,$18) RETURNING id",
                        vec![
                            p.src.clone().into(), project.into(), p.name.clone().into(), p.supplier.clone().into(), m.actual.map(|c| c.0).into(), m.discount.map(|c| c.0).into(),
                            p.stage.map(|s| s.as_str().to_string()).into(), p.delivery.date.into(), p.delivery.raw.clone().into(), m.down.map(|c| c.0).into(), p.down_date.date.into(),
                            p.down_date.raw.clone().into(), m.full.map(|c| c.0).into(), p.full_date.date.into(), p.full_date.raw.clone().into(), p.created.at.into(),
                            p.created.raw.clone().into(), self.opts.actor.into(),
                        ],
                    )
                    .await?;
                self.t("bmp_purchases", 0);
                self.counts.entry(rec.collection).or_default()[1] += 1;
                for (i, b) in p.boq.iter().enumerate() {
                    if let Some(item) = self.m.boq.get(b).copied() {
                        self.txn
                            .execute(stmt("INSERT INTO bmp_purchase_boq (purchase_id, boq_item_id, project_id, ordinal) VALUES ($1,$2,$3,$4)", vec![id.into(), item.into(), project.into(), (i as i32).into()]))
                            .await?;
                        self.t("bmp_purchase_boq", 0);
                    }
                }
                for c in &p.charges {
                    self.txn
                        .execute(stmt(
                            "INSERT INTO bmp_charges (source_id, origin, purchase_id, project_id, charge_date, charge_date_raw, description, amount_cents, paid, created_by) VALUES ($1,'import',$2,$3,$4,$5,$6,$7,$8,$9)",
                            vec![c.src.clone().into(), id.into(), project.into(), c.date.date.into(), c.date.raw.clone().into(), c.description.clone().into(), c.amount.0.into(), c.paid.into(), self.opts.actor.into()],
                        ))
                        .await?;
                    self.t("bmp_charges", 0);
                }
                for b in &p.batches {
                    self.txn
                        .execute(stmt(
                            "INSERT INTO bmp_batches (source_id, origin, purchase_id, project_id, quantity_e4, unit, delivery_date, delivery_date_raw, received, created_by) VALUES ($1,'import',$2,$3,$4,$5,$6,$7,$8,$9)",
                            vec![b.src.clone().into(), id.into(), project.into(), b.quantity.0.into(), b.unit.clone().into(), b.date.date.into(), b.date.raw.clone().into(), b.received.into(), self.opts.actor.into()],
                        ))
                        .await?;
                    self.t("bmp_batches", 0);
                }
                self.attachments("purchase", id, project, &p.attachments).await?;
                id
            }
        };
        self.m.purchases.insert(p.src.clone(), id);
        Ok(())
    }

    async fn income(&mut self, rec: &Rec, i: &PIncome, known: &[String]) -> Result<()> {
        let existing = self.id("SELECT id FROM bmp_incomes WHERE origin = 'import' AND source_id = $1", vec![i.src.clone().into()]).await?;
        let id = match existing {
            Some(id) => {
                self.settle(rec, "bmp_incomes", known).await?;
                id
            }
            None => {
                let project = *self.m.projects.get(&i.project).ok_or_else(|| anyhow!("project {} was not applied", i.project))?;
                let id = self
                    .insert(
                        "INSERT INTO bmp_incomes (source_id, origin, project_id, amount_cents, income_date, income_date_raw, source_sealed, category, notes_sealed, original_id, source_created_at, source_created_at_raw, created_by) \
                         VALUES ($1,'import',$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) RETURNING id",
                        vec![
                            i.src.clone().into(), project.into(), i.amount.map(|c| c.0).into(), i.date.date.into(), i.date.raw.clone().into(), seal_text(&i.source)?.into(),
                            i.category.clone().into(), seal_text(&i.notes)?.into(), i.original_id.clone().into(), i.created.at.into(), i.created.raw.clone().into(), self.opts.actor.into(),
                        ],
                    )
                    .await?;
                self.t("bmp_incomes", 0);
                self.counts.entry(rec.collection).or_default()[1] += 1;
                self.attachments("income", id, project, &i.attachments).await?;
                id
            }
        };
        self.m.incomes.insert(i.src.clone(), id);
        Ok(())
    }

    async fn audit(&mut self, rec: &Rec, a: &PAudit, known: &[String]) -> Result<()> {
        if self.id("SELECT id FROM bmp_audit_events WHERE origin = 'import' AND source_id = $1", vec![a.src.clone().into()]).await?.is_some() {
            return self.settle(rec, "bmp_audit_events", known).await;
        }
        let project = a.project.as_ref().and_then(|p| self.m.projects.get(p)).copied();
        let entity = a.entity.as_ref().and_then(|e| match a.entity_type.as_str() {
            "project" => self.m.projects.get(e),
            "boq" => self.m.boq.get(e),
            "purchase" => self.m.purchases.get(e),
            "income" => self.m.incomes.get(e),
            _ => None,
        });
        self.txn
            .execute(stmt(
                "INSERT INTO bmp_audit_events (at, origin, source_id, legacy_actor, project_id, project_source_id, entity_type, entity_id, entity_source_id, action, summary_sealed, diff_sealed) \
                 VALUES ($1,'import',$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
                vec![
                    a.at.into(), a.src.clone().into(), a.actor.clone().into(), project.into(), a.project.clone().into(), a.entity_type.clone().into(), entity.copied().into(),
                    a.entity.clone().into(), a.action.clone().into(), seal_text(&a.summary)?.into(), seal_json(&a.diff)?.into(),
                ],
            ))
            .await?;
        self.t("bmp_audit_events", 0);
        self.counts.entry(rec.collection).or_default()[1] += 1;
        Ok(())
    }
}

fn table_counts(tables: &BTreeMap<&'static str, [u64; 3]>) -> Value {
    tables.iter().map(|(t, c)| (t.to_string(), json!({ "inserted": c[0], "unchanged": c[1], "different_record_kept": c[2] }))).collect::<Map<_, _>>().into()
}

/// The figures the dashboard shows, as `Totals` again, so the file's and SiteMonitor's compare field by field.
fn shown(r: &TotalsReply) -> Totals {
    let c = |a: &shared::financial::Amount| Cents(a.cents);
    Totals {
        budget: c(&r.budget),
        committed: c(&r.committed),
        paid: c(&r.paid),
        pending: c(&r.pending),
        pending_by_purchase: c(&r.pending_by_purchase),
        overpaid: c(&r.overpaid),
        committed_balance: c(&r.committed_balance),
        income: c(&r.income),
        cash: c(&r.cash),
        variance: c(&r.variance),
        used_permille: r.used_permille,
    }
}

/// Every figure both sides have, in centavos: (name, from the file, from SiteMonitor).
fn figures(file: &Totals, shown: &Totals) -> Vec<(&'static str, i64, i64)> {
    let f = |n: &'static str, a: Cents, b: Cents| (n, a.0, b.0);
    vec![
        f("budget", file.budget, shown.budget),
        f("committed", file.committed, shown.committed),
        f("paid", file.paid, shown.paid),
        f("pending", file.pending, shown.pending),
        f("pending_by_purchase", file.pending_by_purchase, shown.pending_by_purchase),
        f("overpaid", file.overpaid, shown.overpaid),
        f("committed_balance", file.committed_balance, shown.committed_balance),
        f("income", file.income, shown.income),
        f("cash", file.cash, shown.cash),
        f("variance", file.variance, shown.variance),
    ]
}

/// The names of the figures that differ (empty: they reconcile). A difference is reported, never refused (O-54).
pub fn differences(file: &Totals, shown: &Totals) -> Vec<&'static str> {
    figures(file, shown).into_iter().filter(|(_, a, b)| a != b).map(|(n, _, _)| n).collect()
}

/// Per imported project: the file's rows recomputed by the engine against what the dashboard reads back
/// from the database inside the same transaction (D-123). It shows dropped rows and cents bugs; it is
/// not BMP's own dashboard (O-26).
async fn reconcile(txn: &DatabaseTransaction, plan: &Plan, ids: &HashMap<String, Uuid>) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for p in plan.projects() {
        let id = ids.get(&p.src).ok_or_else(|| anyhow!("reconciliation: project {} was not written", p.src))?;
        let shown = shown(&crate::services::financial_totals::project_totals(txn, *id).await.map_err(|e| anyhow!("reconciliation: {e:?}"))?);
        let file = plan.totals(&p.src).map_err(|e| anyhow!("reconciliation: {e:?}"))?;
        let figs: Map<String, Value> = figures(&file, &shown).into_iter().map(|(n, a, b)| (n.to_string(), json!({ "file": a, "sitemonitor": b }))).collect();
        let diff = differences(&file, &shown);
        out.push(json!({ "source_id": p.src, "name": p.name, "figures": figs, "differences": diff, "matches": diff.is_empty() }));
    }
    Ok(out)
}

/// Runs the import inside the caller's transaction (tests roll it back). Returns the report.
pub async fn import_in(txn: &DatabaseTransaction, bytes: &[u8], source_name: &str, opts: &Options) -> Result<Value> {
    let (sha, overridden) = check_hash(bytes, opts.approved_sha256.as_deref(), opts.commit)?;
    let plan = parse(bytes)?;
    let batch: Uuid = txn
        .query_one(stmt(
            "INSERT INTO bmp_import_batches (source_name, source_sha256, approved_override, schema_version, export_scope, created_by) VALUES ($1,$2,$3,'3.3',$4,$5) RETURNING id",
            vec![source_name.into(), sha.clone().into(), overridden.into(), plan.scope.clone().into(), opts.actor.into()],
        ))
        .await?
        .ok_or_else(|| anyhow!("no batch row"))?
        .try_get("", "id")?;
    let mut ap = Applier { txn, opts, batch, m: Maps::default(), tables: BTreeMap::new(), raw: [0; 2], counts: BTreeMap::new(), new_reviews: BTreeMap::new() };

    for rec in &plan.records {
        ap.counts.entry(rec.collection).or_default()[0] += 1;
        let known = ap.known(rec).await?;
        match &rec.typed {
            Some(Typed::Project(p)) => ap.project(rec, p, &known).await?,
            Some(Typed::Boq(b)) => ap.boq(rec, b, &known).await?,
            Some(Typed::Purchase(p)) => ap.purchase(rec, p, &known).await?,
            Some(Typed::Income(i)) => ap.income(rec, i, &known).await?,
            Some(Typed::Audit(a)) => ap.audit(rec, a, &known).await?,
            None => {}
        }
        ap.archive(rec).await?;
    }
    for ((kind, coll, key), details) in &plan.reviews {
        ap.review(kind, coll, key, &details.join("; ")).await?;
    }

    let counts: Map<String, Value> = ap.counts.iter().map(|(k, c)| (k.to_string(), json!({ "source": c[0], "typed_inserted": c[1], "typed_unchanged": c[2], "different_record_kept": c[3] }))).collect();
    let projects: Vec<Value> = plan
        .projects()
        .map(|p| {
            let t = plan.totals(&p.src).ok();
            json!({ "source_id": p.src, "name": p.name, "totals": t })
        })
        .collect();
    let reconciliation = reconcile(txn, &plan, &ap.m.projects).await?;
    let report = json!({
        "mode": if opts.commit { "commit" } else { "dry run (rolled back)" },
        "source": { "name": source_name, "sha256": sha, "approved_override": overridden, "scope": plan.scope },
        "counts": counts,
        "typed_tables": table_counts(&ap.tables),
        "raw_records": { "inserted": ap.raw[0], "seen_again": ap.raw[1] },
        "review_items": ap.new_reviews.iter().map(|(r, c)| (r.clone(), json!({ "raised": c[0], "new": c[1] }))).collect::<Map<_, _>>(),
        "projects": projects,
        "reconciliation": reconciliation,
        "reconciled": reconciliation.iter().all(|r| r["matches"] == true),
        "coverage": plan.coverage,
    });
    txn.execute(stmt(
        "UPDATE bmp_import_batches SET counts = $2, coverage = $3 WHERE id = $1",
        vec![batch.into(), json!({ "collections": report["counts"], "typed_tables": report["typed_tables"], "raw_records": report["raw_records"], "review_items": report["review_items"] }).into(), report["coverage"].clone().into()],
    ))
    .await?;
    if opts.commit {
        let reason = vault::seal(&Value::String(format!("import-financial {source_name} sha256 {sha}")))?;
        let after = vault::seal(&report["counts"])?;
        txn.execute(stmt(
            "INSERT INTO bmp_audit_events (origin, actor, entity_type, entity_id, action, after_sealed, reason_sealed) VALUES ('native',$1,'import',$2,'IMPORT',$3,$4)",
            vec![opts.actor.into(), batch.into(), after.into(), reason.into()],
        ))
        .await?;
    }
    Ok(report)
}

/// A dry run unless `opts.commit`; the same code path either way.
pub async fn run(db: &DatabaseConnection, bytes: &[u8], source_name: &str, opts: &Options) -> Result<Value> {
    ensure!(!bytes.is_empty(), "refused: the file is empty (nothing was written)");
    let txn = db.begin().await?;
    let report = import_in(&txn, bytes, source_name, opts).await?;
    if opts.commit {
        txn.commit().await?;
    } else {
        txn.rollback().await?;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../tests/fixtures/bmp_v33_synthetic.json");
    const V31: &str = include_str!("../../tests/fixtures/bmp_v31_synthetic.json");

    fn plan() -> Plan {
        parse(FIXTURE.as_bytes()).unwrap()
    }

    fn fixture_sha() -> String {
        digest(FIXTURE.as_bytes())
    }

    // ---- no database ----

    #[test]
    fn the_demo_project_totals_come_from_the_fixture_through_the_engine() {
        // Spec 13A / 07:6 / BMP-1193-03, in centavos: budget 267,200, committed 247,000, paid 96,000,
        // pending 151,000, income 300,000, cash 204,000. Nothing here is forced: the totals are computed.
        let t = plan().totals("proj_demo_1").unwrap();
        assert_eq!(
            (t.budget.0, t.committed.0, t.paid.0, t.pending.0, t.income.0, t.cash.0),
            (26_720_000, 24_700_000, 9_600_000, 15_100_000, 30_000_000, 20_400_000)
        );
        // Found in the BMP demo seed itself, not forced: the LED strips cost 26,000 - 1,000 = 25,000 but
        // the full payment is 26,000, so that purchase is overpaid by 1,000. V3.3's pending clamps the
        // project total (151,000); the per-purchase view does not let the overpayment hide what is owed (152,000).
        assert_eq!((t.pending_by_purchase.0, t.overpaid.0, t.variance.0), (15_200_000, 100_000, 2_020_000));
        assert_eq!(t.cash.format(), "\u{20b1}204,000.00");
    }

    #[test]
    fn the_comparison_names_exactly_the_field_that_differs() {
        let a = plan().totals("proj_demo_1").unwrap();
        assert!(differences(&a, &a).is_empty());
        let mut b = a;
        b.paid = Cents(a.paid.0 - 1);
        assert_eq!(differences(&a, &b), ["paid"]);
    }

    #[test]
    fn the_demo_records_raise_only_the_overpayment_the_seed_contains() {
        let p = plan();
        let demo: Vec<_> = p.reviews.keys().filter(|(_, _, key)| key.contains("demo")).collect();
        assert_eq!(demo.len(), 1, "{demo:?}");
        assert!(p.has("Overpaid", "purchases", "pur_demo_2"));
    }

    #[test]
    fn every_record_keeps_its_exact_text() {
        let p = plan();
        let per = |c: &str| p.records.iter().filter(|r| r.collection == c).count();
        assert_eq!([per("projects"), per("boq_items"), per("purchases"), per("incomes"), per("audit_logs")], [2, 7, 9, 3, 5]);
        assert!(p.records.iter().all(|r| FIXTURE.contains(&r.text) && r.sha256 == digest(r.text.as_bytes())));
        let typed = |c: &str| p.records.iter().filter(|r| r.collection == c && r.typed.is_some()).count();
        assert_eq!([typed("projects"), typed("boq_items"), typed("purchases"), typed("incomes"), typed("audit_logs")], [2, 7, 7, 3, 3]);
    }

    #[test]
    fn each_edge_case_raises_its_review_item() {
        let p = plan();
        for (kind, coll, key) in [
            ("AmbiguousFullPayment", "purchases", "edge_pur_1"),
            ("UndatedPayment", "purchases", "edge_pur_2"),
            ("UnknownKey", "purchases", "edge_pur_2"),
            ("BrokenReference", "purchases", "edge_pur_2"),
            ("MissingFlag", "purchases", "edge_pur_2"),
            ("BadAttachment", "purchases", "edge_pur_2"),
            ("BadStage", "purchases", "edge_pur_3"),
            ("BadDate", "purchases", "edge_pur_3"),
            ("RoundedAmount", "purchases", "edge_pur_3"),
            ("Overpaid", "purchases", "edge_pur_4"),
            ("Duplicate", "purchases", "edge_pur_4"),
            ("BrokenReference", "purchases", "edge_pur_5"),
            ("RoundedAmount", "boq_items", "edge_boq_1"),
            ("EstimateMismatch", "boq_items", "edge_boq_1"),
            ("RoundedQuantity", "boq_items", "edge_boq_3"),
            ("BadCategory", "boq_items", "edge_boq_3"),
            ("BadAmount", "incomes", "edge_inc_2"),
            ("BadDate", "incomes", "edge_inc_2"),
            ("BadAuditRow", "audit_logs", "aud_bad_1"),
            ("BadAuditRow", "audit_logs", "aud_bad_2"),
            ("UnknownCollection", "$", "settings"),
        ] {
            assert!(p.has(kind, coll, key), "{kind} {coll} {key} was not raised: {:?}", p.reviews.keys().collect::<Vec<_>>());
        }
        // Only what the fixture holds: the unambiguous purchase raises nothing about its flag.
        assert!(!p.has("AmbiguousFullPayment", "purchases", "edge_pur_4"));
        assert!(p.reviews.keys().all(|(kind, _, _)| REVIEW_KINDS.contains(&kind.as_str())));
    }

    #[test]
    fn what_cannot_be_read_stays_null_with_its_text_never_invented() {
        let p = plan();
        let pur = |id: &str| p.purchases().find(|x| x.src == id).unwrap();
        let three = pur("edge_pur_3");
        assert_eq!(three.stage, None);
        assert_eq!((three.delivery.date, three.delivery.raw.as_deref()), (None, Some("31/09/2026")));
        assert_eq!((three.created.at, three.created.raw.as_deref()), (None, Some("not a time")));
        assert_eq!(three.money.actual, Some(Cents(100_001)), "1000.005 rounds half away from zero");
        let two = pur("edge_pur_2");
        assert_eq!(two.boq, ["edge_boq_1"], "the link to a BOQ item the file lacks is not made");
        assert_eq!(two.down_date, Day::default());
        assert_eq!(two.charges[0].paid, None, "a missing paid flag stays unknown");
        assert_eq!(two.attachments.len(), 1);
        assert_eq!(two.attachments[0].mime, "image/png");
        let inc = p.incomes().find(|i| i.src == "edge_inc_2").unwrap();
        assert_eq!((inc.amount, inc.date.date, inc.date.raw.as_deref()), (None, None, Some("2026-02-30")));
        let boq = p.boq().find(|b| b.src == "edge_boq_3").unwrap();
        assert_eq!((boq.quantity, boq.category.as_deref()), (Some(Qty(12_346)), None));
        let project = p.projects().find(|x| x.src == "proj_demo_1").unwrap();
        assert_eq!(project.created.at.unwrap().to_rfc3339(), "2026-08-01T00:00:00+00:00", "epoch milliseconds become an instant");
        assert_eq!(project.start.date.unwrap().to_string(), "2026-08-01");
    }

    #[test]
    fn the_ambiguous_full_payment_follows_v33s_own_formula() {
        let p = plan();
        let one = p.purchases().find(|x| x.src == "edge_pur_1").unwrap();
        assert_eq!(one.money.full_includes_charges, None);
        let pay = one.money.payment().unwrap();
        // 10,000 does not reach the effective price 10,800, so V3.3 reads the paid charge (500) as extra.
        assert_eq!((pay.total.0, pay.paid_charges.0, pay.charges_in_full, pay.inferred), (1_050_000, 50_000, false, true));
        assert_eq!(one.money.effective_price().unwrap().0, 1_080_000);
    }

    #[test]
    fn an_attachment_is_stored_only_when_its_bytes_are_the_picture_or_pdf_it_claims() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
        assert!(real_kind("image/png", png) && real_kind("application/pdf", b"%PDF-1.7\n"));
        assert!(!real_kind("image/jpeg", png), "the label must match the bytes");
        assert!(!real_kind("image/png", b"<html><script>alert(1)</script>"), "a page labelled as a picture");
        assert!(!real_kind("application/pdf", b"<html>") && !real_kind("text/html", b"<html>") && !real_kind("image/svg+xml", b"<svg/>"));
        let mut reviews = Reviews::new();
        let mut cx = Cx { reviews: &mut reviews, coll: "purchases", key: "p1".into() };
        let html = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode("<html><script>alert(1)</script>"));
        assert!(attachments(&mut cx, &json!({ "attachments": [html] })).is_empty(), "nothing is stored");
        assert!(reviews.keys().any(|(kind, _, key)| kind == "BadAttachment" && key == "p1"), "a review item says so");
    }

    #[test]
    fn records_without_an_id_are_kept_apart_for_review_and_never_overwrite_each_other() {
        // BMP C-1: records without an `id` overwrote each other.
        let p = parse(br#"{"version":"3.3","projects":[{"name":"A"},{"name":"B"},{"id":"  ","name":"C"}]}"#).unwrap();
        let kept: Vec<(&str, bool)> = p.records.iter().map(|r| (r.key.as_str(), r.typed.is_none())).collect();
        assert_eq!(kept, [("#1", true), ("#2", true), ("#3", true)], "each stays raw under its own place in the file");
        assert!(["#1", "#2", "#3"].iter().all(|k| p.has("BadType", "projects", k)));
        assert_eq!(p.projects().count(), 0);
    }

    #[test]
    fn a_date_only_value_is_the_manila_day() {
        // H-13: V3.3 took "today" as the UTC date, a day behind in Manila before 08:00.
        let t = |s: &str| s.parse::<DateTime<Utc>>().unwrap();
        assert_eq!(manila_day(t("2026-12-06T15:59:59Z")).unwrap().to_string(), "2026-12-06");
        assert_eq!(manila_day(t("2026-12-06T16:00:00Z")).unwrap().to_string(), "2026-12-07");
        assert_eq!(manila_midnight(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()), Some(t("2026-12-06T16:00:00Z")));
    }

    #[test]
    fn only_v33_is_accepted() {
        let refused = parse(V31.as_bytes()).unwrap_err().to_string();
        assert!(refused.contains("3.1") && refused.contains("only 3.3"), "{refused}");
        assert!(parse(br#"{"projects":[]}"#).unwrap_err().to_string().contains("no version"));
        assert!(parse(br#"{"version":3.3}"#).is_err(), "a number is not the string V3.3 writes");
        assert!(parse(br#"{"version":"3.30"}"#).is_err());
        assert!(parse(b"[]").is_err() && parse(b"not json").is_err());
        assert!(parse(br#"{"version":"3.3","projects":{}}"#).is_err());
        assert!(parse(br#"{"version":"3.3"}"#).unwrap().records.is_empty());
    }

    #[test]
    fn a_dry_run_needs_no_approval_and_a_commit_needs_the_files_own_hash() {
        let sha = fixture_sha();
        assert_eq!(check_hash(FIXTURE.as_bytes(), None, false).unwrap(), (sha.clone(), false));
        let refused = check_hash(FIXTURE.as_bytes(), None, true).unwrap_err().to_string();
        assert!(refused.contains(&sha), "{refused}");
        assert!(check_hash(FIXTURE.as_bytes(), Some(&"0".repeat(64)), true).is_err());
        assert_eq!(check_hash(FIXTURE.as_bytes(), Some(&sha.to_uppercase()), true).unwrap(), (sha, true));
    }

    #[test]
    fn the_field_coverage_names_every_register_row_and_reports_unknown_keys() {
        let p = plan();
        let fields = p.coverage["fields"].as_array().unwrap();
        assert_eq!(fields.len(), FIELDS.len());
        for f in FIELDS {
            let row = fields.iter().find(|r| r["row"] == f.row).unwrap_or_else(|| panic!("{} is not in the coverage report", f.row));
            assert_eq!(row["key"], f.key);
            assert!(row["destination"].as_str().unwrap().len() > 3);
        }
        let by = |e: &str| p.coverage["unknown_by_entity"][e]["unknown"].clone();
        assert_eq!(by("purchase"), json!({ "remarks": 1 }));
        for e in ["project", "boq", "charge", "batch", "income", "audit"] {
            assert_eq!(by(e), json!({}), "{e}");
        }
        let amount = fields.iter().find(|r| r["row"] == "BMP-505-PUR-06").unwrap();
        assert_eq!((amount["present"].as_u64(), amount["absent"].as_u64()), (Some(9), Some(0)).into(), "{amount}");
    }

    // ---- database tests (skip without SITEMONITOR_TEST_DATABASE_URL) ----

    async fn scalar(db: &impl ConnectionTrait, sql: &str) -> i64 {
        db.query_one(Statement::from_string(DbBackend::Postgres, sql)).await.unwrap().unwrap().try_get("", "n").unwrap()
    }

    fn opts(commit: bool) -> Options {
        Options { commit, approved_sha256: Some(fixture_sha()), upload_dir: None, actor: None }
    }

    fn bmp_tables() -> Vec<&'static str> {
        crate::tables::ALL.iter().map(|(t, _)| *t).filter(|t| t.starts_with("bmp_") || t.starts_with("fin_")).collect()
    }

    #[tokio::test]
    async fn a_dry_run_writes_nothing() {
        let Some(db) = crate::testdb::connect().await else { return };
        // It truncates nothing, but its import holds BMP tables while the other tests empty them; the guard's lock keeps them apart.
        let txn = db.begin().await.unwrap();
        crate::testdb::estate_lock(&txn).await;
        let mut before = vec![];
        for t in bmp_tables() {
            before.push(scalar(&db, &format!("SELECT COUNT(*) AS n FROM {t}")).await);
        }
        let report = run(&db, FIXTURE.as_bytes(), "synthetic.json", &Options { approved_sha256: None, ..opts(false) }).await.unwrap();
        assert_eq!(report["mode"], "dry run (rolled back)");
        let mut after = vec![];
        for t in bmp_tables() {
            after.push(scalar(&db, &format!("SELECT COUNT(*) AS n FROM {t}")).await);
        }
        assert_eq!(before, after);
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn the_import_reconciles_with_what_the_dashboard_reads_back() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        crate::testdb::estate_lock(&txn).await;
        txn.execute_unprepared(&format!("TRUNCATE {}", bmp_tables().join(", "))).await.unwrap();
        let report = import_in(&txn, FIXTURE.as_bytes(), "synthetic.json", &opts(true)).await.unwrap();
        assert_eq!(report["reconciled"], true);
        let rows = report["reconciliation"].as_array().unwrap();
        assert!(!rows.is_empty());
        assert!(rows.iter().all(|r| r["matches"] == true && r["differences"].as_array().unwrap().is_empty()));
        assert!(rows.iter().any(|r| r["figures"]["committed"]["sitemonitor"].as_i64().unwrap() != 0), "a real figure was compared");
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn a_commit_is_exact_idempotent_sealed_and_never_overwrites() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        crate::testdb::estate_lock(&txn).await;
        txn.execute_unprepared(&format!("TRUNCATE {}", bmp_tables().join(", "))).await.unwrap();
        let first = import_in(&txn, FIXTURE.as_bytes(), "synthetic.json", &opts(true)).await.unwrap();
        for (table, n) in [
            ("bmp_projects", 2), ("bmp_boq_items", 7), ("bmp_purchases", 7), ("bmp_purchase_boq", 5), ("bmp_charges", 3), ("bmp_batches", 3), ("bmp_incomes", 3),
            ("bmp_attachments", 1), ("bmp_audit_events", 4), ("bmp_import_batches", 1), ("bmp_raw_records", 26),
        ] {
            assert_eq!(scalar(&txn, &format!("SELECT COUNT(*) AS n FROM {table}")).await, n, "{table}");
        }
        assert_eq!(first["raw_records"]["inserted"], 26);
        assert_eq!(first["projects"][0]["totals"]["paid"], 9_600_000);
        // Every review item the plan holds is in the queue, once, open.
        let reviews = parse(FIXTURE.as_bytes()).unwrap().reviews.len() as i64;
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM bmp_review_items WHERE status = 'Open'").await, reviews);
        // Unknowns are NULL, never invented; the imported flag is unknown.
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM bmp_purchases WHERE origin = 'import' AND full_includes_charges IS NOT NULL").await, 0);
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM bmp_purchases WHERE source_id = 'edge_pur_3' AND stage IS NULL AND delivery_date IS NULL AND delivery_date_raw = '31/09/2026' AND source_created_at IS NULL").await, 1);
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM bmp_charges WHERE source_id = 'chg_e3' AND paid IS NULL").await, 1);
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM bmp_purchases WHERE source_id = 'pur_demo_1' AND down_cents = 7000000 AND down_date = '2026-08-05'").await, 1);
        // The archive opens to the record's own text.
        let row = txn
            .query_one(Statement::from_string(DbBackend::Postgres, "SELECT raw_sealed AS v FROM bmp_raw_records WHERE collection = 'purchases' AND source_key = 'edge_pur_2'"))
            .await
            .unwrap()
            .unwrap();
        let text = vault::open(row.try_get::<Value>("", "v").unwrap()).unwrap();
        assert!(FIXTURE.contains(text.as_str().unwrap()) && text.as_str().unwrap().contains("a key V3.3 does not name"));
        // No synthetic free text is readable in a sealed column.
        for (table, column) in vault::BMP_SEALED {
            let n = scalar(&txn, &format!("SELECT COUNT(*) AS n FROM {table} WHERE {column}::text ~ '(Aris Thorne|Synthetic Client|Progress billing|Synthetic note|Mobilization|Created purchase|Narra)'")).await;
            assert_eq!(n, 0, "{table}.{column} holds plain text");
        }
        assert_eq!(vault::plain_counts(&txn).await.unwrap()["financial_sealed_plain"], 0);
        assert_eq!(vault::verify(&txn).await.unwrap()["bmp_projects.client_sealed"]["failed"], 0);

        // A second commit of the same file changes nothing and raises nothing new.
        let second = import_in(&txn, FIXTURE.as_bytes(), "synthetic.json", &opts(true)).await.unwrap();
        for (table, c) in second["typed_tables"].as_object().unwrap() {
            assert_eq!(c["inserted"], 0, "{table}");
        }
        assert_eq!(second["raw_records"]["inserted"], 0);
        for (kind, c) in second["review_items"].as_object().unwrap() {
            assert_eq!(c["new"], 0, "{kind}");
        }
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM bmp_purchases").await, 7);

        // The same id with other text is a review item, and the earlier row is untouched.
        let changed = FIXTURE.replace("Heritage Timberworks", "Another Supplier");
        let third = import_in(&txn, changed.as_bytes(), "changed.json", &Options { approved_sha256: Some(digest(changed.as_bytes())), ..opts(true) }).await.unwrap();
        assert_eq!(third["typed_tables"]["bmp_purchases"]["different_record_kept"], 1);
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM bmp_purchases WHERE source_id = 'pur_demo_1' AND supplier = 'Heritage Timberworks'").await, 1);
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM bmp_review_items WHERE kind = 'SourceMismatch' AND source_key = 'pur_demo_1'").await, 1);

        // The audit trail is append-only.
        assert!(txn.execute_unprepared("DELETE FROM bmp_audit_events").await.is_err());
        txn.rollback().await.unwrap();
        let txn = db.begin().await.unwrap();
        crate::testdb::estate_lock(&txn).await;
        txn.execute_unprepared(&format!("TRUNCATE {}", bmp_tables().join(", "))).await.unwrap();
        import_in(&txn, FIXTURE.as_bytes(), "synthetic.json", &opts(true)).await.unwrap();
        assert!(txn.execute_unprepared("UPDATE bmp_audit_events SET legacy_actor = 'x'").await.is_err());
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn a_refused_file_leaves_no_batch_behind() {
        let Some(db) = crate::testdb::connect().await else { return };
        let before = scalar(&db, "SELECT COUNT(*) AS n FROM bmp_import_batches").await;
        let o = Options { commit: true, approved_sha256: Some(digest(V31.as_bytes())), upload_dir: None, actor: None };
        assert!(run(&db, V31.as_bytes(), "old.json", &o).await.unwrap_err().to_string().contains("only 3.3"));
        assert!(run(&db, FIXTURE.as_bytes(), "synthetic.json", &Options { approved_sha256: None, ..opts(true) }).await.is_err());
        assert_eq!(scalar(&db, "SELECT COUNT(*) AS n FROM bmp_import_batches").await, before);
    }
}
