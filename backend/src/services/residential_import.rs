//! Residential export importer (`backend import-residential <file> [--commit] [--approved-sha256 <hex>]`).
//!
//! One transaction, the same code path for a dry run (rolled back) and a commit. Every record
//! is archived byte for byte (sealed) in `res_raw_records`; typed rows are upserted beside it by
//! source id and only written when a value changed. Nothing is closed, verified or invented:
//! links that do not resolve become NULL plus a `res_review_items` row.
//!
//! Order: hash, validate, catalogs, zones and rooms, people, equipment, orders and plans, tasks,
//! approvals and reminders, replacements and follow-ups, settings.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{anyhow, bail, ensure, Result};
use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime, TimeZone, Utc};
use sea_orm::{ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend, Statement, TransactionTrait};
use serde_json::{json, value::RawValue, Map, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::services::vault;

/// The export this importer was written against (see `docs/merge/unified-integration/SOURCE_REGISTER.md`).
/// Any other file needs `--approved-sha256 <its actual hash>`.
pub const EXPECTED_SHA256: &str = "099356f9d47dc26b4ba0667c6c3a6c4c70742b16a669c563da1b4498f414bfa5";

/// Counts the baseline export held: printed beside the actual ones, never asserted.
const BASELINE: &[(&str, u64)] = &[
    ("zones", 13), ("rooms", 102), ("workOrders", 2523), ("workOrderTasks", 7571), ("plannedTasks", 346),
    ("legacyEquipment", 916), ("activityTypes", 423), ("taskPresets", 1014), ("approvals", 2523),
    ("technicians", 16), ("guards", 16), ("reminders", 7), ("replacementRequests", 2), ("replacementFollowUps", 0),
];

const K_TOP: &[&str] = &[
    "_meta", "exportedAt", "workOrders", "workOrderTasks", "approvals", "reminders", "activityTypes", "taskPresets", "zones",
    "legacyEquipment", "plannedTasks", "replacementRequests", "replacementFollowUps", "rooms", "technicians", "guards", "settings",
];
const K_META: &[&str] = &["version", "categories"];
const K_ORDER: &[&str] = &["activity_type_id", "completed_at", "created_at", "end_time", "estimated_minutes", "id", "notes", "rooms", "scheduled_date", "start_time", "status", "technician_names", "zone_id", "zone_wide"];
const K_TASK: &[&str] = &["equipment_action", "equipment_action_custom", "equipment_id", "equipment_label", "id", "label", "order", "status", "work_order_id"];
const K_APPROVAL: &[&str] = &["approved", "id", "notes", "reminder_at", "reminder_dismissed", "requested_at", "requested_guard", "responded_at", "responder", "work_order_id"];
const K_REMINDER: &[&str] = &["approval_id", "created_at", "dismissed", "fire_at", "id", "work_order_id"];
const K_ACTIVITY: &[&str] = &["icon", "id", "name", "order"];
const K_PRESET: &[&str] = &["activity_type_id", "id", "label", "order"];
const K_ZONE: &[&str] = &["id", "level", "name", "order", "overdue_threshold_days", "warning_threshold_days"];
const K_EQUIPMENT: &[&str] = &["brand", "category", "eol_date", "id", "install_date", "installed_by", "label", "lifespan_days", "notes", "parts", "quantity", "room", "serial_or_batch", "status", "zone_id"];
const K_PLAN: &[&str] = &["activity_type_id", "created_at", "end_time", "estimated_minutes", "id", "notes", "rooms", "scheduled_date", "start_time", "status", "task_labels", "technician_names", "zone_id", "zone_wide"];
const K_SETTINGS: &[&str] = &["supervisor_name", "_reminderChecking", "lastBackupSerial", "_activityLogBackfilled", "_activityLogAdditionalBackfilled", "_activityLogRoomRepaired"];
const K_REPLACEMENT: &[&str] = &["decision", "device_id", "forwarded_at", "forwarded_by", "id", "part_id", "part_name", "po_confirmed", "po_confirmed_at", "po_reference", "reason", "responded_at", "responded_by", "response_notes", "scope", "submitted_at", "submitted_by"];
const K_PERSON: &[&str] = &["active", "name"];

pub(crate) const DEFECT_WORDS: &[&str] = &["leak", "crack", "broken", "damage", "not working"];

pub struct Options {
    pub commit: bool,
    pub approved_sha256: Option<String>,
}

// ---- pure helpers (unit-tested without a database) ----

/// Returns (actual hash, whether the approved-hash override was needed).
pub fn check_hash(bytes: &[u8], approved: Option<&str>) -> Result<(String, bool)> {
    let sha = format!("{:x}", Sha256::digest(bytes));
    if sha == EXPECTED_SHA256 {
        return Ok((sha, false));
    }
    match approved {
        Some(a) if a.trim().eq_ignore_ascii_case(&sha) => Ok((sha, true)),
        _ => bail!("refused: this file's SHA-256 is {sha}, not the registered export ({EXPECTED_SHA256}). Check it against SOURCE_REGISTER.md; to import it anyway pass --approved-sha256 {sha}"),
    }
}

pub fn check_version(meta: &Value) -> Result<()> {
    ensure!(meta.get("version").and_then(Value::as_i64) == Some(2), "refused: _meta.version must be 2 (nothing was written)");
    Ok(())
}

pub fn parse_date(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    (s.len() == 10).then(|| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()).flatten()
}

/// RFC 3339 to UTC; a value without an offset is Asia/Manila local time.
pub fn parse_timestamp(s: &str) -> Option<DateTime<Utc>> {
    let s = s.trim();
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Some(t.with_timezone(&Utc));
    }
    // shortcut: Asia/Manila has no DST; switch to chrono-tz if another zone is needed
    let manila = FixedOffset::east_opt(8 * 3600)?;
    ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M"]
        .iter()
        .find_map(|f| NaiveDateTime::parse_from_str(s, f).ok())
        .and_then(|n| manila.from_local_datetime(&n).single())
        .map(|t| t.with_timezone(&Utc))
}

/// Per key: how many records hold a non-null value, an explicit null, or no key; plus keys outside `known`.
pub fn coverage(records: &[&Value], known: &[&str]) -> Value {
    let mut keys: BTreeMap<String, [u64; 3]> = known.iter().map(|k| (k.to_string(), [0; 3])).collect();
    let mut unknown: BTreeMap<String, u64> = BTreeMap::new();
    for r in records {
        let obj = r.as_object();
        for (k, c) in keys.iter_mut() {
            match obj.and_then(|o| o.get(k)) {
                None => c[2] += 1,
                Some(Value::Null) => c[1] += 1,
                Some(_) => c[0] += 1,
            }
        }
        for k in obj.into_iter().flat_map(|o| o.keys()).filter(|k| !known.contains(&k.as_str())) {
            *unknown.entry(k.clone()).or_default() += 1;
        }
    }
    let keys: Map<String, Value> = keys.into_iter().map(|(k, c)| (k, json!({ "present": c[0], "null": c[1], "absent": c[2] }))).collect();
    json!({ "records": records.len(), "keys": keys, "unknown": unknown })
}

fn txt(v: &Value, k: &str) -> Option<String> {
    match v.get(k)? {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}
fn idref(v: &Value, k: &str) -> Option<String> {
    txt(v, k).filter(|s| !s.trim().is_empty())
}
fn int(v: &Value, k: &str) -> Option<i64> {
    match v.get(k)? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f.round() as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}
fn flag(v: &Value, k: &str) -> Option<bool> {
    v.get(k)?.as_bool()
}
/// A JSON text value (or null) for a column.
fn sv(v: &Value, k: &str) -> Value {
    txt(v, k).map(Value::String).unwrap_or(Value::Null)
}
fn iv(v: &Value, k: &str) -> Value {
    int(v, k).map(Value::from).unwrap_or(Value::Null)
}
fn bv(v: &Value, k: &str) -> Value {
    flag(v, k).map(Value::from).unwrap_or(Value::Null)
}
fn arr(v: &Value, k: &str) -> Vec<Value> {
    v.get(k).and_then(Value::as_array).cloned().unwrap_or_default()
}
fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}
fn obj(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(o) => o,
        _ => Map::new(),
    }
}
fn stmt(sql: &str, values: Vec<sea_orm::Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Postgres, sql, values)
}
fn key_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

struct Rec {
    text: String,
    v: Value,
}

struct Source {
    top: BTreeMap<String, Box<RawValue>>,
}

impl Source {
    /// Hash is checked by the caller; this refuses a file that is not the expected shape or version.
    fn parse(bytes: &[u8]) -> Result<Self> {
        let top: BTreeMap<String, Box<RawValue>> = serde_json::from_slice(bytes).map_err(|e| anyhow!("refused: not a JSON object ({e})"))?;
        let meta: Value = serde_json::from_str(top.get("_meta").ok_or_else(|| anyhow!("refused: no _meta (nothing was written)"))?.get())?;
        check_version(&meta)?;
        Ok(Self { top })
    }
    fn value(&self, name: &str) -> Value {
        self.top.get(name).and_then(|r| serde_json::from_str(r.get()).ok()).unwrap_or(Value::Null)
    }
    fn records(&self, name: &str) -> Result<Vec<Rec>> {
        let Some(raw) = self.top.get(name) else { return Ok(vec![]) };
        let items: Vec<Box<RawValue>> = serde_json::from_str(raw.get()).map_err(|_| anyhow!("refused: {name} is not an array"))?;
        items.into_iter().map(|r| Ok(Rec { v: serde_json::from_str(r.get())?, text: r.get().to_string() })).collect()
    }
}

// ---- the import ----

#[derive(Default)]
struct Maps {
    zones: HashMap<String, Uuid>,
    zone_rows: Vec<(String, String, Uuid)>,
    activities: HashMap<String, Uuid>,
    rooms: HashMap<(Uuid, String), Uuid>,
    aliases: HashSet<(Uuid, String)>,
    technicians: HashMap<String, Vec<Uuid>>,
    guards: HashMap<String, Vec<Uuid>>,
    equipment: HashMap<String, Uuid>,
    orders: HashMap<String, Uuid>,
    completed: HashSet<String>,
    approvals: HashMap<String, Uuid>,
}

struct Imp<'a> {
    txn: &'a DatabaseTransaction,
    batch: Uuid,
    now: DateTime<Utc>,
    m: Maps,
    tables: BTreeMap<String, [u64; 3]>,
    raw: [u64; 2],
    counts: BTreeMap<String, [u64; 3]>,
    reviews: BTreeMap<String, [u64; 2]>,
    raised: HashSet<(String, String, String)>,
    by_status: BTreeMap<String, BTreeMap<String, u64>>,
    by_zone: BTreeMap<String, BTreeMap<String, u64>>,
    coverage: Map<String, Value>,
}

enum Kind {
    Date,
    Stamp,
}

impl Imp<'_> {
    fn count(&mut self, coll: &str, i: usize, n: u64) {
        self.counts.entry(coll.into()).or_default()[i] += n;
    }

    async fn review(&mut self, rule: &str, coll: &str, key: &str, detail: &str) -> Result<()> {
        if !self.raised.insert((rule.into(), coll.into(), key.into())) {
            return Ok(());
        }
        let n = self
            .txn
            .execute(stmt(
                "INSERT INTO res_review_items (batch_id, collection, source_key, rule, detail) VALUES ($1,$2,$3,$4,$5) ON CONFLICT (rule, collection, source_key) DO NOTHING",
                vec![self.batch.into(), coll.into(), key.into(), rule.into(), detail.into()],
            ))
            .await?
            .rows_affected();
        let e = self.reviews.entry(rule.into()).or_default();
        e[0] += 1;
        e[1] += n;
        Ok(())
    }

    async fn archive(&mut self, coll: &str, key: &str, ordinal: usize, text: &str) -> Result<()> {
        let sha = format!("{:x}", Sha256::digest(text.as_bytes()));
        let sealed = vault::seal(&Value::String(text.into()))?;
        let fresh: bool = self
            .txn
            .query_one(stmt(
                "INSERT INTO res_raw_records (first_batch_id, last_batch_id, collection, source_key, ordinal, raw_sha256, raw_sealed) VALUES ($1,$1,$2,$3,$4,$5,$6) \
                 ON CONFLICT (collection, source_key, raw_sha256) DO UPDATE SET last_batch_id = EXCLUDED.last_batch_id RETURNING (xmax = 0) AS fresh",
                vec![self.batch.into(), coll.into(), key.into(), (ordinal as i32).into(), sha.into(), sealed.into()],
            ))
            .await?
            .map(|r| r.try_get("", "fresh"))
            .transpose()?
            .unwrap_or(false);
        self.raw[if fresh { 0 } else { 1 }] += 1;
        self.count(coll, 1, 1);
        Ok(())
    }

    /// Upserts one typed row found by `key`; writes only the columns whose value changed.
    /// `*_sealed` fields are given in plain form and sealed here. Returns the row's `id` when it has one.
    async fn put(&mut self, table: &str, key: &[(&str, String)], fields: Map<String, Value>) -> Result<Option<Uuid>> {
        let wheres: Vec<String> = key.iter().enumerate().map(|(i, (c, _))| format!("{table}.{c}::text = ${}", i + 1)).collect();
        let key_params = || key.iter().map(|(_, v)| sea_orm::Value::from(v.clone())).collect::<Vec<_>>();
        let existing = self
            .txn
            .query_one(stmt(&format!("SELECT to_jsonb({table}) AS j FROM {table} WHERE {}", wheres.join(" AND ")), key_params()))
            .await?
            .map(|r| r.try_get::<Value>("", "j"))
            .transpose()?;
        let sealed_fields = |fields: &Map<String, Value>| -> Result<Map<String, Value>> {
            fields.iter().map(|(c, v)| Ok::<_, anyhow::Error>((c.clone(), if c.ends_with("_sealed") && !v.is_null() { vault::seal(v)? } else { v.clone() }))).collect()
        };
        let cols = |names: &[&String]| names.iter().map(|c| c.as_str()).collect::<Vec<_>>().join(", ");
        let names: Vec<&String> = fields.keys().collect();
        let id_of = |j: &Value| j.get("id").and_then(Value::as_str).and_then(|s| s.parse().ok());
        let Some(existing) = existing else {
            let row = self
                .txn
                .query_one(stmt(
                    &format!("INSERT INTO {table} AS x ({0}) SELECT {0} FROM jsonb_populate_record(NULL::{table}, $1) RETURNING to_jsonb(x) AS j", cols(&names)),
                    vec![Value::Object(sealed_fields(&fields)?).into()],
                ))
                .await?
                .ok_or_else(|| anyhow!("{table}: insert returned no row"))?;
            self.tables.entry(table.into()).or_default()[0] += 1;
            return Ok(id_of(&row.try_get::<Value>("", "j")?));
        };
        // Compare in Postgres' own JSON form, so dates, numbers and NULLs read the same on both sides.
        let normal = self
            .txn
            .query_one(stmt(&format!("SELECT to_jsonb(r) AS j FROM jsonb_populate_record(NULL::{table}, $1) r"), vec![Value::Object(fields.clone()).into()]))
            .await?
            .ok_or_else(|| anyhow!("{table}: no normal form"))?
            .try_get::<Value>("", "j")?;
        let mut changed = vec![];
        for c in &names {
            let old = existing.get(c.as_str()).cloned().unwrap_or(Value::Null);
            let old = if c.ends_with("_sealed") { vault::open(old)? } else { old };
            if old != normal[c.as_str()] {
                changed.push(*c);
            }
        }
        if !changed.is_empty() {
            let set = changed.iter().map(|c| format!("{c} = r.{c}")).collect::<Vec<_>>().join(", ");
            let sealed = sealed_fields(&fields)?;
            let mut params = vec![Value::Object(sealed).into()];
            params.extend(key_params());
            let wheres: Vec<String> = key.iter().enumerate().map(|(i, (c, _))| format!("{table}.{c}::text = ${}", i + 2)).collect();
            self.txn
                .execute(stmt(&format!("UPDATE {table} SET {set} FROM jsonb_populate_record(NULL::{table}, $1) r WHERE {}", wheres.join(" AND ")), params))
                .await?;
        }
        self.tables.entry(table.into()).or_default()[if changed.is_empty() { 2 } else { 1 }] += 1;
        Ok(id_of(&existing))
    }

    /// Archives a collection's records and returns the first occurrence of each id (with its key).
    async fn load(&mut self, src: &Source, coll: &str, known: &[&str]) -> Result<Vec<(String, Rec)>> {
        let recs = src.records(coll)?;
        self.count(coll, 0, recs.len() as u64);
        let mut seen = HashSet::new();
        let mut out = vec![];
        let mut objs: Vec<Value> = vec![];
        for (i, rec) in recs.into_iter().enumerate() {
            let id = rec.v.get("id").filter(|v| v.is_string() || v.is_number()).map(key_text);
            let key = id.clone().unwrap_or_else(|| format!("#{i}"));
            self.archive(coll, &key, i, &rec.text).await?;
            let Some(o) = rec.v.as_object() else {
                self.review("UnknownKey", coll, &key, "the record is not an object").await?;
                continue;
            };
            let extra: Vec<&str> = o.keys().map(String::as_str).filter(|k| !known.contains(k)).collect();
            if !extra.is_empty() {
                self.review("UnknownKey", coll, &key, &format!("keys not in the spec: {}", extra.join(", "))).await?;
            }
            objs.push(rec.v.clone());
            if id.is_some() && !seen.insert(key.clone()) {
                self.review("Duplicate", coll, &key, "the id appears more than once; the first is typed, both are archived").await?;
                continue;
            }
            out.push((key, rec));
        }
        // coverage over every object record, duplicates included
        self.coverage.insert(coll.into(), coverage(&objs.iter().collect::<Vec<_>>(), known));
        Ok(out)
    }

    async fn when(&mut self, f: &mut Map<String, Value>, rec: &Value, k: &str, col: &str, kind: Kind, coll: &str, key: &str) -> Result<()> {
        let raw = txt(rec, k);
        let parsed = match raw.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            None => Value::Null,
            Some(s) => {
                let p = match kind {
                    Kind::Date => parse_date(s).map(|d| d.to_string()),
                    Kind::Stamp => parse_timestamp(s).map(|t| t.to_rfc3339()),
                };
                match p {
                    Some(p) => Value::String(p),
                    None => {
                        self.review("BadTimestamp", coll, key, &format!("{k} cannot be read as a date or time; the raw text is kept")).await?;
                        Value::Null
                    }
                }
            }
        };
        f.insert(col.into(), parsed);
        f.insert(format!("{col}_raw"), raw.map(Value::String).unwrap_or(Value::Null));
        Ok(())
    }

    fn tally(&mut self, coll: &str, status: Option<&str>, zone: Option<&str>) {
        if let Some(s) = status {
            *self.by_status.entry(coll.into()).or_default().entry(s.into()).or_default() += 1;
        }
        *self.by_zone.entry(coll.into()).or_default().entry(zone.unwrap_or("(none)").into()).or_default() += 1;
    }

    /// The zone row for a record's `zone_id`; an id absent from `zones` becomes a historical placeholder.
    async fn zone(&mut self, rec: &Value, coll: &str, key: &str) -> Result<Option<Uuid>> {
        let Some(sid) = idref(rec, "zone_id") else { return Ok(None) };
        if let Some(id) = self.m.zones.get(&sid) {
            return Ok(Some(*id));
        }
        self.review("UnmappedZone", coll, key, &format!("zone {sid} is not in zones; a historical placeholder holds it")).await?;
        let fields = obj(json!({ "source_id": sid, "name": format!("Historical zone {sid}"), "historical": true }));
        let id = self.put("res_zones", &[("source_id", sid.clone())], fields).await?.ok_or_else(|| anyhow!("zone without id"))?;
        self.m.zones.insert(sid, id);
        Ok(Some(id))
    }

    async fn activity(&mut self, rec: &Value, coll: &str, key: &str) -> Result<Value> {
        let Some(sid) = idref(rec, "activity_type_id") else { return Ok(Value::Null) };
        match self.m.activities.get(&sid) {
            Some(id) => Ok(json!(id)),
            None => {
                self.review("UnresolvedActivity", coll, key, &format!("activity {sid} is not in activityTypes")).await?;
                Ok(Value::Null)
            }
        }
    }

    /// Exact roster match: every name must match exactly one person of the kind.
    async fn roster(&mut self, names: &[Value], technicians: bool, coll: &str, key: &str) -> Result<()> {
        for n in names {
            let name = n.as_str().unwrap_or_default();
            let map = if technicians { &self.m.technicians } else { &self.m.guards };
            if map.get(name).map(Vec::len) != Some(1) {
                return self.review("NameMatch", coll, key, "a name has no unique exact roster match").await;
            }
        }
        Ok(())
    }

    async fn add_alias(&mut self, room: Uuid, label: &str, origin: &str) -> Result<()> {
        if self.m.aliases.insert((room, label.to_string())) {
            self.txn
                .execute(stmt(
                    "INSERT INTO res_room_aliases (room_id, alias_sealed, origin) VALUES ($1,$2,$3)",
                    vec![room.into(), vault::seal(&Value::String(label.into()))?.into(), origin.into()],
                ))
                .await?;
            self.tables.entry("res_room_aliases".into()).or_default()[0] += 1;
        } else {
            self.tables.entry("res_room_aliases".into()).or_default()[2] += 1;
        }
        Ok(())
    }

    async fn room(&mut self, zone: Option<Uuid>, label: &str, origin: &str, coll: &str, key: &str) -> Result<Option<Uuid>> {
        let found = zone.and_then(|z| self.m.rooms.get(&(z, norm(label))).copied());
        match found {
            Some(room) => {
                self.add_alias(room, label, origin).await?;
                Ok(Some(room))
            }
            None => {
                self.review("UnmappedRoom", coll, key, "a room label matches no alias in its zone").await?;
                Ok(None)
            }
        }
    }

    /// Room rows of an order or plan (`table` keyed by `parent_col`).
    async fn room_rows(&mut self, table: &str, parent_col: &str, parent: Uuid, zone: Option<Uuid>, rooms: &[Value], origin: &str, coll: &str, key: &str) -> Result<()> {
        for (i, label) in rooms.iter().enumerate() {
            let text = label.as_str().map(String::from).unwrap_or_else(|| label.to_string());
            let room = self.room(zone, &text, origin, coll, key).await?;
            let fields = obj(json!({ parent_col: parent, "ordinal": i, "room_id": room, "room_raw_sealed": text }));
            self.put(table, &[(parent_col, parent.to_string()), ("ordinal", i.to_string())], fields).await?;
        }
        self.txn.execute(stmt(&format!("DELETE FROM {table} WHERE {parent_col} = $1 AND ordinal >= $2"), vec![parent.into(), (rooms.len() as i32).into()])).await?;
        Ok(())
    }

    async fn run(&mut self, src: &Source) -> Result<()> {
        // Anything outside the spec is archived and reported, never dropped.
        for name in src.top.keys().filter(|k| !K_TOP.contains(&k.as_str())) {
            self.review("UnknownCollection", name, name, "a top-level key the spec does not list; archived as is").await?;
            self.archive(name, name, 0, src.top[name].get()).await?;
            self.count(name, 0, 1);
        }
        for name in ["_meta", "exportedAt"] {
            if let Some(raw) = src.top.get(name) {
                self.archive(name, "$", 0, raw.get()).await?;
                self.count(name, 0, 1);
            }
        }
        self.coverage.insert("_meta".into(), coverage(&[&src.value("_meta")], K_META));

        // catalogs
        for (key, rec) in self.load(src, "activityTypes", K_ACTIVITY).await? {
            let v = &rec.v;
            let fields = obj(json!({ "source_id": key, "name": sv(v, "name"), "icon": sv(v, "icon"), "sort_order": iv(v, "order") }));
            if let Some(id) = self.put("res_activity_types", &[("source_id", key.clone())], fields).await? {
                self.m.activities.insert(key, id);
            }
            self.count("activityTypes", 2, 1);
        }
        for (key, rec) in self.load(src, "taskPresets", K_PRESET).await? {
            let v = &rec.v;
            let activity = self.activity(v, "taskPresets", &key).await?;
            let fields = obj(json!({ "source_id": key, "activity_type_id": activity, "label": sv(v, "label"), "sort_order": iv(v, "order") }));
            self.put("res_task_presets", &[("source_id", key)], fields).await?;
            self.count("taskPresets", 2, 1);
        }

        // zones and rooms
        for (key, rec) in self.load(src, "zones", K_ZONE).await? {
            let v = &rec.v;
            let name = txt(v, "name").unwrap_or_default();
            let fields = obj(json!({
                "source_id": key, "name": name, "level": sv(v, "level"), "sort_order": iv(v, "order"),
                "overdue_threshold_days": iv(v, "overdue_threshold_days"), "warning_threshold_days": iv(v, "warning_threshold_days"), "historical": false
            }));
            if let Some(id) = self.put("res_zones", &[("source_id", key.clone())], fields).await? {
                self.m.zones.insert(key.clone(), id);
                self.m.zone_rows.push((key, name, id));
            }
            self.count("zones", 2, 1);
        }
        self.rooms(src).await?;

        // people
        for (coll, kind, technicians) in [("technicians", "Technician", true), ("guards", "Guard", false)] {
            for (key, rec) in self.load(src, coll, K_PERSON).await? {
                let v = &rec.v;
                let name = txt(v, "name").unwrap_or_default();
                let fields = obj(json!({ "kind": kind, "source_key": key, "name_sealed": name, "active": flag(v, "active").unwrap_or(false) }));
                if let Some(id) = self.put("res_people", &[("kind", kind.into()), ("source_key", key)], fields).await? {
                    let map = if technicians { &mut self.m.technicians } else { &mut self.m.guards };
                    map.entry(name).or_default().push(id);
                }
                self.count(coll, 2, 1);
            }
        }

        // equipment
        for (key, rec) in self.load(src, "legacyEquipment", K_EQUIPMENT).await? {
            let v = &rec.v;
            let zone = self.zone(v, "legacyEquipment", &key).await?;
            let status = txt(v, "status");
            self.tally("legacyEquipment", status.as_deref(), idref(v, "zone_id").as_deref());
            let room_raw = idref(v, "room");
            let room = match &room_raw {
                Some(label) => self.room(zone, label, "equipment", "legacyEquipment", &key).await?,
                None => None,
            };
            let mut f = obj(json!({
                "source_id": key, "zone_id": zone, "room_id": room, "room_raw_sealed": sv(v, "room"), "label": sv(v, "label"), "category": sv(v, "category"),
                "brand": sv(v, "brand"), "serial_or_batch": sv(v, "serial_or_batch"), "quantity": iv(v, "quantity"), "status": sv(v, "status"),
                "lifespan_days": iv(v, "lifespan_days"), "installed_by_sealed": sv(v, "installed_by"), "notes_sealed": sv(v, "notes"),
                "parts": Value::Array(arr(v, "parts")), "tracked": shared::residential_assets::is_tracked(int(v, "quantity").map(|q| q.clamp(i32::MIN as i64, i32::MAX as i64) as i32))
            }));
            self.when(&mut f, v, "install_date", "install_date", Kind::Date, "legacyEquipment", &key).await?;
            self.when(&mut f, v, "eol_date", "eol_date", Kind::Date, "legacyEquipment", &key).await?;
            if let Some(id) = self.put("res_equipment", &[("source_id", key.clone())], f).await? {
                self.m.equipment.insert(key, id);
            }
            self.count("legacyEquipment", 2, 1);
        }

        self.orders(src).await?;
        self.plans(src).await?;
        self.tasks(src).await?;
        self.approvals(src).await?;

        // replacements and follow-ups
        for (key, rec) in self.load(src, "replacementRequests", K_REPLACEMENT).await? {
            let v = &rec.v;
            let device_sid = idref(v, "device_id");
            let device = match &device_sid {
                Some(sid) => {
                    let d = self.m.equipment.get(sid).copied();
                    if d.is_none() {
                        self.review("UnresolvedAsset", "replacementRequests", &key, &format!("equipment {sid} is not in legacyEquipment")).await?;
                    }
                    d
                }
                None => None,
            };
            let mut f = obj(json!({
                "source_id": key, "device_id": device, "device_source_id": device_sid, "part_id": sv(v, "part_id"), "part_name": sv(v, "part_name"),
                "scope": sv(v, "scope"), "reason_sealed": sv(v, "reason"), "decision": sv(v, "decision"), "submitted_by_sealed": sv(v, "submitted_by"),
                "responded_by_sealed": sv(v, "responded_by"), "response_notes_sealed": sv(v, "response_notes"), "forwarded_by_sealed": sv(v, "forwarded_by"),
                "po_confirmed": bv(v, "po_confirmed"), "po_reference": sv(v, "po_reference")
            }));
            for k in ["submitted_at", "responded_at", "forwarded_at", "po_confirmed_at"] {
                self.when(&mut f, v, k, k, Kind::Stamp, "replacementRequests", &key).await?;
            }
            self.put("res_replacement_requests", &[("source_id", key)], f).await?;
            self.count("replacementRequests", 2, 1);
        }
        // No follow-up shape is known: a record is archived and queued, never typed.
        for (key, _) in self.load(src, "replacementFollowUps", &[]).await? {
            self.review("UnknownKey", "replacementFollowUps", &key, "a follow-up record exists; its shape is not in the spec").await?;
        }

        // settings
        let settings = src.value("settings");
        self.count("settings", 0, 1);
        if let Some(raw) = src.top.get("settings") {
            let entries: BTreeMap<String, Box<RawValue>> = serde_json::from_str(raw.get()).unwrap_or_default();
            for (i, (k, r)) in entries.iter().enumerate() {
                self.archive("settings", k, i, r.get()).await?;
                if !K_SETTINGS.contains(&k.as_str()) {
                    self.review("UnknownKey", "settings", k, "a setting the spec does not list").await?;
                }
            }
        }
        self.coverage.insert("settings".into(), coverage(&[&settings], K_SETTINGS));
        if settings.get("supervisor_name").and_then(Value::as_str).map_or(true, |s| s.trim().is_empty()) {
            self.review("MissingSupervisor", "settings", "supervisor_name", "supervisor_name is blank or missing").await?;
        }
        Ok(())
    }

    async fn rooms(&mut self, src: &Source) -> Result<()> {
        let Some(raw) = src.top.get("rooms") else { return Ok(()) };
        let entries: BTreeMap<String, Box<RawValue>> = serde_json::from_str(raw.get()).map_err(|_| anyhow!("refused: rooms is not an object"))?;
        self.count("rooms", 0, 0);
        let rows = self.txn.query_all(stmt("SELECT room_id, alias_sealed FROM res_room_aliases", vec![])).await?;
        for r in rows {
            let alias = vault::open(r.try_get::<Value>("", "alias_sealed")?)?;
            self.m.aliases.insert((r.try_get("", "room_id")?, alias.as_str().unwrap_or_default().to_string()));
        }
        for (i, (code, raw)) in entries.iter().enumerate() {
            self.archive("rooms", code, i, raw.get()).await?;
            let labels: Vec<Value> = match serde_json::from_str(raw.get()) {
                Ok(l) => l,
                Err(_) => {
                    self.review("UnknownKey", "rooms", code, "the entry is not an array of labels").await?;
                    continue;
                }
            };
            self.count("rooms", 0, labels.len() as u64);
            let matches: Vec<Uuid> = self.m.zone_rows.iter().filter(|(sid, name, _)| sid == code || name == code).map(|(_, _, id)| *id).collect::<HashSet<_>>().into_iter().collect();
            let zone = (matches.len() == 1).then(|| matches[0]);
            if zone.is_none() {
                self.review("UnmappedRoom", "rooms", code, "the zone code matches no single zone").await?;
            }
            for (n, label) in labels.iter().enumerate() {
                let text = label.as_str().map(String::from).unwrap_or_else(|| label.to_string());
                let fields = obj(json!({ "zone_code": code, "zone_id": zone, "label_sealed": text, "sort_order": n }));
                let Some(id) = self.put("res_rooms", &[("zone_code", code.clone()), ("sort_order", n.to_string())], fields).await? else { continue };
                if let Some(z) = zone {
                    self.m.rooms.entry((z, norm(&text))).or_insert(id);
                }
                self.add_alias(id, &text, "directory").await?;
                self.count("rooms", 2, 1);
            }
        }
        Ok(())
    }

    async fn orders(&mut self, src: &Source) -> Result<()> {
        for (key, rec) in self.load(src, "workOrders", K_ORDER).await? {
            let v = &rec.v;
            let zone = self.zone(v, "workOrders", &key).await?;
            let activity = self.activity(v, "workOrders", &key).await?;
            let status = txt(v, "status");
            self.tally("workOrders", status.as_deref(), idref(v, "zone_id").as_deref());
            let completed = status.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("completed")) || idref(v, "completed_at").is_some();
            let names = arr(v, "technician_names");
            self.roster(&names, true, "workOrders", &key).await?;
            let notes = txt(v, "notes");
            let mut f = obj(json!({
                "source_id": key, "zone_id": zone, "zone_wide": flag(v, "zone_wide").unwrap_or(false), "activity_type_id": activity, "status": sv(v, "status"),
                "import_status": if completed { "historical_completed" } else { "historical_open" }, "start_time_raw": sv(v, "start_time"), "end_time_raw": sv(v, "end_time"),
                "estimated_minutes": iv(v, "estimated_minutes"), "notes_sealed": sv(v, "notes"),
                "technician_names_sealed": if v.get("technician_names").is_some_and(Value::is_array) { Value::Array(names) } else { Value::Null }
            }));
            self.when(&mut f, v, "scheduled_date", "scheduled_date", Kind::Date, "workOrders", &key).await?;
            self.when(&mut f, v, "completed_at", "completed_at", Kind::Stamp, "workOrders", &key).await?;
            self.when(&mut f, v, "created_at", "source_created_at", Kind::Stamp, "workOrders", &key).await?;
            if let Some(id) = self.put("res_work_orders", &[("source_id", key.clone())], f).await? {
                self.m.orders.insert(key.clone(), id);
                let rooms = arr(v, "rooms");
                self.room_rows("res_work_order_rooms", "work_order_id", id, zone, &rooms, "order", "workOrders", &key).await?;
            }
            if completed {
                self.m.completed.insert(key.clone());
                let lower = notes.unwrap_or_default().to_lowercase();
                if DEFECT_WORDS.iter().any(|w| lower.contains(w)) {
                    self.review("DefectNote", "workOrders", &key, "the notes of a completed order mention a possible defect; for a person to classify").await?;
                }
            }
            self.count("workOrders", 2, 1);
        }
        Ok(())
    }

    async fn plans(&mut self, src: &Source) -> Result<()> {
        for (key, rec) in self.load(src, "plannedTasks", K_PLAN).await? {
            let v = &rec.v;
            let zone = self.zone(v, "plannedTasks", &key).await?;
            let activity = self.activity(v, "plannedTasks", &key).await?;
            self.tally("plannedTasks", txt(v, "status").as_deref(), idref(v, "zone_id").as_deref());
            let names = arr(v, "technician_names");
            self.roster(&names, true, "plannedTasks", &key).await?;
            let mut f = obj(json!({
                "source_id": key, "zone_id": zone, "zone_wide": flag(v, "zone_wide").unwrap_or(false), "activity_type_id": activity, "status": sv(v, "status"),
                "start_time_raw": sv(v, "start_time"), "end_time_raw": sv(v, "end_time"), "estimated_minutes": iv(v, "estimated_minutes"), "notes_sealed": sv(v, "notes"),
                "technician_names_sealed": if v.get("technician_names").is_some_and(Value::is_array) { Value::Array(names) } else { Value::Null },
                "task_labels": Value::Array(arr(v, "task_labels"))
            }));
            self.when(&mut f, v, "scheduled_date", "scheduled_date", Kind::Date, "plannedTasks", &key).await?;
            self.when(&mut f, v, "created_at", "source_created_at", Kind::Stamp, "plannedTasks", &key).await?;
            if let Some(id) = self.put("res_planned_tasks", &[("source_id", key.clone())], f).await? {
                let rooms = arr(v, "rooms");
                self.room_rows("res_planned_task_rooms", "planned_task_id", id, zone, &rooms, "plan", "plannedTasks", &key).await?;
            }
            self.count("plannedTasks", 2, 1);
        }
        Ok(())
    }

    async fn tasks(&mut self, src: &Source) -> Result<()> {
        for (key, rec) in self.load(src, "workOrderTasks", K_TASK).await? {
            let v = &rec.v;
            let parent = idref(v, "work_order_id");
            let order = parent.as_ref().and_then(|p| self.m.orders.get(p)).copied();
            if order.is_none() {
                self.review("OrphanTask", "workOrderTasks", &key, "the parent order is missing").await?;
            }
            let eq_sid = idref(v, "equipment_id");
            let equipment = match &eq_sid {
                Some(sid) => {
                    let e = self.m.equipment.get(sid).copied();
                    if e.is_none() {
                        self.review("UnresolvedAsset", "workOrderTasks", &key, &format!("equipment {sid} is not in legacyEquipment")).await?;
                    }
                    e
                }
                None => None,
            };
            let status = txt(v, "status");
            self.tally("workOrderTasks", status.as_deref(), None);
            let done = status.as_deref().is_some_and(|s| ["done", "completed", "complete"].contains(&s.to_lowercase().as_str()));
            if !done && parent.as_ref().is_some_and(|p| self.m.completed.contains(p)) {
                self.review("IncompleteTaskUnderCompleted", "workOrderTasks", &key, "a completed order has a task that is not done").await?;
            }
            let fields = obj(json!({
                "source_id": key, "work_order_id": order, "label": sv(v, "label"), "sort_order": iv(v, "order"), "status": sv(v, "status"), "equipment_id": equipment,
                "equipment_source_id": eq_sid, "equipment_label": sv(v, "equipment_label"), "equipment_action": sv(v, "equipment_action"),
                "equipment_action_custom": sv(v, "equipment_action_custom")
            }));
            self.put("res_work_order_tasks", &[("source_id", key)], fields).await?;
            self.count("workOrderTasks", 2, 1);
        }
        self.project_events().await
    }

    /// One asset event for each imported task that names equipment or an action: at the order's completion time,
    /// unmatched equipment kept by its id and label. Inside the import's transaction; running it again changes
    /// nothing that did not change (the UNIQUE index on the task), and an event whose task no longer qualifies goes.
    async fn project_events(&mut self) -> Result<()> {
        let qualifies = "NULLIF(btrim(coalesce(t.equipment_action, '')), '') IS NOT NULL OR t.equipment_id IS NOT NULL OR NULLIF(btrim(coalesce(t.equipment_label, '')), '') IS NOT NULL";
        self.txn
            .execute(stmt(
                &format!(
                    "DELETE FROM res_asset_events e WHERE e.origin = 'import' AND NOT EXISTS (SELECT 1 FROM res_work_order_tasks t WHERE t.id = e.task_id AND t.origin = 'import' AND ({qualifies}))"
                ),
                vec![],
            ))
            .await?;
        self.txn
            .execute(stmt(
                &format!(
                    "INSERT INTO res_asset_events AS e (equipment_id, equipment_source_id, label, action, custom_action, work_order_id, task_id, at, at_raw, origin)                      SELECT t.equipment_id, t.equipment_source_id, t.equipment_label, t.equipment_action, t.equipment_action_custom, t.work_order_id, t.id, o.completed_at, o.completed_at_raw, 'import'                      FROM res_work_order_tasks t LEFT JOIN res_work_orders o ON o.id = t.work_order_id WHERE t.origin = 'import' AND ({qualifies})                      ON CONFLICT (task_id) WHERE origin = 'import' DO UPDATE SET equipment_id = EXCLUDED.equipment_id, equipment_source_id = EXCLUDED.equipment_source_id, label = EXCLUDED.label,                      action = EXCLUDED.action, custom_action = EXCLUDED.custom_action, work_order_id = EXCLUDED.work_order_id, at = EXCLUDED.at, at_raw = EXCLUDED.at_raw                      WHERE (e.equipment_id, e.equipment_source_id, e.label, e.action, e.custom_action, e.work_order_id, e.at, e.at_raw) IS DISTINCT FROM                      (EXCLUDED.equipment_id, EXCLUDED.equipment_source_id, EXCLUDED.label, EXCLUDED.action, EXCLUDED.custom_action, EXCLUDED.work_order_id, EXCLUDED.at, EXCLUDED.at_raw)"
                ),
                vec![],
            ))
            .await?;
        Ok(())
    }

    async fn approvals(&mut self, src: &Source) -> Result<()> {
        for (key, rec) in self.load(src, "approvals", K_APPROVAL).await? {
            let v = &rec.v;
            let order = idref(v, "work_order_id").and_then(|p| self.m.orders.get(&p).copied());
            if order.is_none() {
                self.review("OrphanTask", "approvals", &key, "the parent order is missing").await?;
            }
            let guard = match idref(v, "requested_guard") {
                Some(name) => {
                    let ids = self.m.guards.get(&name).cloned().unwrap_or_default();
                    if ids.len() != 1 {
                        self.review("NameMatch", "approvals", &key, "the requested guard has no unique exact roster match").await?;
                    }
                    (ids.len() == 1).then(|| ids[0])
                }
                None => None,
            };
            let mut f = obj(json!({
                "source_id": key, "work_order_id": order, "approved": bv(v, "approved"), "reminder_dismissed": bv(v, "reminder_dismissed"), "guard_id": guard,
                "requested_guard_sealed": sv(v, "requested_guard"), "responder_sealed": sv(v, "responder"), "notes_sealed": sv(v, "notes")
            }));
            for k in ["requested_at", "responded_at", "reminder_at"] {
                self.when(&mut f, v, k, k, Kind::Stamp, "approvals", &key).await?;
            }
            if let Some(id) = self.put("res_access_requests", &[("source_id", key.clone())], f).await? {
                self.m.approvals.insert(key, id);
            }
            self.tally("approvals", None, None);
            self.count("approvals", 2, 1);
        }
        for (key, rec) in self.load(src, "reminders", K_REMINDER).await? {
            let v = &rec.v;
            let approval = idref(v, "approval_id").and_then(|p| self.m.approvals.get(&p).copied());
            let order = idref(v, "work_order_id").and_then(|p| self.m.orders.get(&p).copied());
            if approval.is_none() || order.is_none() {
                self.review("OrphanTask", "reminders", &key, "the approval or the order of the reminder is missing").await?;
            }
            let mut f = obj(json!({ "source_id": key, "approval_id": approval, "work_order_id": order, "dismissed": bv(v, "dismissed") }));
            self.when(&mut f, v, "created_at", "created_at", Kind::Stamp, "reminders", &key).await?;
            self.when(&mut f, v, "fire_at", "fire_at", Kind::Stamp, "reminders", &key).await?;
            let fire = f["fire_at"].as_str().and_then(|s| DateTime::parse_from_rfc3339(s).ok());
            if flag(v, "dismissed") != Some(true) && fire.is_some_and(|t| t < self.now) {
                self.review("StaleReminder", "reminders", &key, "an undismissed reminder whose time has passed").await?;
            }
            self.put("res_reminders", &[("source_id", key)], f).await?;
            self.count("reminders", 2, 1);
        }
        Ok(())
    }
}

fn table_counts(tables: &BTreeMap<String, [u64; 3]>) -> Value {
    tables.iter().map(|(t, c)| (t.clone(), json!({ "inserted": c[0], "updated": c[1], "unchanged": c[2] }))).collect::<Map<_, _>>().into()
}

/// Runs the import inside the caller's transaction (tests roll it back). Returns the report.
pub async fn import_in(txn: &DatabaseTransaction, bytes: &[u8], source_name: &str, opts: &Options) -> Result<Value> {
    let (sha, overridden) = check_hash(bytes, opts.approved_sha256.as_deref())?;
    let src = Source::parse(bytes)?;
    let batch: Uuid = txn
        .query_one(stmt(
            "INSERT INTO res_import_batches (source_name, source_sha256, approved_override, schema_version) VALUES ($1,$2,$3,2) RETURNING id",
            vec![source_name.into(), sha.clone().into(), overridden.into()],
        ))
        .await?
        .ok_or_else(|| anyhow!("no batch row"))?
        .try_get("", "id")?;
    let mut imp = Imp {
        txn, batch, now: Utc::now(), m: Maps::default(), tables: BTreeMap::new(), raw: [0; 2], counts: BTreeMap::new(), reviews: BTreeMap::new(),
        raised: HashSet::new(), by_status: BTreeMap::new(), by_zone: BTreeMap::new(), coverage: Map::new(),
    };
    imp.run(&src).await?;

    let exported_raw = src.top.get("exportedAt").and_then(|r| serde_json::from_str::<Value>(r.get()).ok()).and_then(|v| txt(&json!({ "x": v }), "x"));
    let exported = exported_raw.as_deref().and_then(parse_timestamp);
    if exported_raw.is_some() && exported.is_none() {
        imp.review("BadTimestamp", "exportedAt", "$", "exportedAt cannot be read as a time; the raw text is kept").await?;
    }
    let serial = txt(&src.value("settings"), "lastBackupSerial");
    imp.coverage.insert("exportedAt".into(), json!({ "records": 1 }));

    let counts: Map<String, Value> = imp.counts.iter().map(|(k, c)| (k.clone(), json!({ "source": c[0], "archived": c[1], "typed": c[2] }))).collect();
    let reconciliation: Map<String, Value> = BASELINE
        .iter()
        .map(|(k, b)| (k.to_string(), json!({ "baseline": b, "actual": imp.counts.get(*k).map_or(0, |c| c[0]) })))
        .collect();
    let report = json!({
        "mode": if opts.commit { "commit" } else { "dry run (rolled back)" },
        "source": { "name": source_name, "sha256": sha, "approved_override": overridden, "exported_at": exported, "serial": serial },
        "counts": counts,
        "reconciliation": reconciliation,
        "typed_tables": table_counts(&imp.tables),
        "raw_records": { "inserted": imp.raw[0], "seen_again": imp.raw[1] },
        "by_status": imp.by_status,
        "by_zone": imp.by_zone,
        "coverage": imp.coverage,
        "review_items": imp.reviews.iter().map(|(r, c)| (r.clone(), json!({ "raised": c[0], "new": c[1] }))).collect::<Map<_, _>>(),
    });
    txn.execute(stmt(
        "UPDATE res_import_batches SET exported_at = $2::text::timestamptz, exported_at_raw = $3, source_serial = $4, counts = $5, coverage = $6, reconciliation = $7 WHERE id = $1",
        vec![
            batch.into(), exported.map(|t| t.to_rfc3339()).into(), exported_raw.into(), serial.into(), Value::Object(counts_of(&report)).into(),
            report["coverage"].clone().into(), report["reconciliation"].clone().into(),
        ],
    ))
    .await?;
    if opts.commit {
        txn.execute(stmt(
            "INSERT INTO res_audit_events (entity, entity_id, action, after, reason) VALUES ('res_import_batches', $1, 'import', $2, $3)",
            vec![batch.to_string().into(), report["counts"].clone().into(), format!("import-residential {source_name} sha256 {sha}").into()],
        ))
        .await?;
    }
    Ok(report)
}

fn counts_of(report: &Value) -> Map<String, Value> {
    obj(json!({ "collections": report["counts"], "typed_tables": report["typed_tables"], "raw_records": report["raw_records"], "review_items": report["review_items"] }))
}

/// The CLI entry: dry run unless `commit`; the same code path either way.
pub async fn run(db: &DatabaseConnection, bytes: &[u8], source_name: &str, opts: &Options) -> Result<Value> {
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

    const FIXTURE: &str = include_str!("../../tests/fixtures/residential_synthetic.json");

    fn fixture_sha() -> String {
        format!("{:x}", Sha256::digest(FIXTURE.as_bytes()))
    }

    #[test]
    fn a_file_with_another_hash_is_refused_unless_its_own_hash_is_approved() {
        let sha = fixture_sha();
        let refused = check_hash(FIXTURE.as_bytes(), None).unwrap_err().to_string();
        assert!(refused.contains(&sha), "{refused}");
        assert!(check_hash(FIXTURE.as_bytes(), Some(&"0".repeat(64))).is_err(), "another hash does not approve it");
        assert_eq!(check_hash(FIXTURE.as_bytes(), Some(&sha)).unwrap(), (sha, true));
    }

    #[test]
    fn only_version_2_is_accepted_and_nothing_else_is_read_first() {
        assert!(check_version(&json!({ "version": 2 })).is_ok());
        assert!(check_version(&json!({ "version": 3 })).is_err());
        assert!(check_version(&json!({})).is_err());
        assert!(Source::parse(br#"{"_meta":{"version":1}}"#).is_err());
        assert!(Source::parse(br#"{"zones":[]}"#).is_err());
        assert!(Source::parse(FIXTURE.as_bytes()).is_ok());
    }

    #[test]
    fn dates_and_timestamps_with_and_without_an_offset() {
        assert_eq!(parse_date("2026-11-01").unwrap().to_string(), "2026-11-01");
        assert!(parse_date("2026-13-01").is_none() && parse_date("01/11/2026").is_none() && parse_date("").is_none());
        assert_eq!(parse_timestamp("2026-11-01T10:00:00+08:00").unwrap().to_rfc3339(), "2026-11-01T02:00:00+00:00");
        assert_eq!(parse_timestamp("2026-11-01T02:00:00.000Z").unwrap().to_rfc3339(), "2026-11-01T02:00:00+00:00");
        // No offset: Asia/Manila local time.
        assert_eq!(parse_timestamp("2026-10-30T08:00:00").unwrap().to_rfc3339(), "2026-10-30T00:00:00+00:00");
        assert!(parse_timestamp("not a time").is_none());
    }

    #[test]
    fn coverage_counts_present_null_absent_and_unknown_keys() {
        let (a, b, c) = (json!({ "x": 1, "y": null, "z": 1 }), json!({ "x": null }), json!({ "x": 2, "y": 3 }));
        let cov = coverage(&[&a, &b, &c], &["x", "y", "w"]);
        assert_eq!(cov["records"], 3);
        assert_eq!(cov["keys"]["x"], json!({ "present": 2, "null": 1, "absent": 0 }));
        assert_eq!(cov["keys"]["y"], json!({ "present": 1, "null": 1, "absent": 1 }));
        assert_eq!(cov["keys"]["w"], json!({ "present": 0, "null": 0, "absent": 3 }));
        assert_eq!(cov["unknown"], json!({ "z": 1 }));
    }

    #[test]
    fn raw_record_text_survives_byte_for_byte() {
        let src = Source::parse(FIXTURE.as_bytes()).unwrap();
        let recs = src.records("legacyEquipment").unwrap();
        assert_eq!(recs.len(), 5);
        assert!(FIXTURE.contains(&recs[3].text), "the archived text is the file's own text");
        assert!(recs[3].text.contains("\"extra_flag\": true"));
    }

    // ---- database tests (skip without SITEMONITOR_TEST_DATABASE_URL) ----

    async fn scalar(db: &impl ConnectionTrait, sql: &str) -> i64 {
        db.query_one(Statement::from_string(DbBackend::Postgres, sql)).await.unwrap().unwrap().try_get("", "n").unwrap()
    }

    fn opts(commit: bool) -> Options {
        Options { commit, approved_sha256: Some(fixture_sha()) }
    }

    fn res_tables() -> Vec<&'static str> {
        crate::tables::ALL.iter().map(|(t, _)| *t).filter(|t| t.starts_with("res_") || *t == "fin_replacement_links").collect()
    }

    async fn total_rows(db: &impl ConnectionTrait) -> Vec<i64> {
        let mut out = vec![];
        for t in res_tables() {
            out.push(scalar(db, &format!("SELECT COUNT(*) AS n FROM {t}")).await);
        }
        out
    }

    #[tokio::test]
    async fn a_dry_run_writes_nothing() {
        let Some(db) = crate::testdb::connect().await else { return };
        let before = total_rows(&db).await;
        let report = run(&db, FIXTURE.as_bytes(), "synthetic.json", &opts(false)).await.unwrap();
        assert_eq!(report["mode"], "dry run (rolled back)");
        assert_eq!(total_rows(&db).await, before);
    }

    #[tokio::test]
    async fn a_commit_is_exact_and_a_second_commit_changes_nothing() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        // A clean slate inside this transaction, which is rolled back at the end.
        let all = res_tables().join(", ");
        crate::testdb::estate_lock(&txn).await;
        txn.execute_unprepared(&format!("TRUNCATE {all}")).await.unwrap();
        let first = import_in(&txn, FIXTURE.as_bytes(), "synthetic.json", &opts(true)).await.unwrap();

        for (table, n) in [
            ("res_zones", 4), ("res_rooms", 4), ("res_room_aliases", 5), ("res_people", 4), ("res_activity_types", 3), ("res_task_presets", 4),
            ("res_equipment", 5), ("res_work_orders", 4), ("res_work_order_rooms", 4), ("res_work_order_tasks", 8), ("res_access_requests", 4),
            ("res_reminders", 3), ("res_planned_tasks", 3), ("res_planned_task_rooms", 2), ("res_replacement_requests", 2), ("res_replacement_followups", 0),
            ("res_import_batches", 1), ("res_audit_events", 1),
        ] {
            assert_eq!(scalar(&txn, &format!("SELECT COUNT(*) AS n FROM {table}")).await, n, "{table}");
        }
        // 3 records per collection archived (duplicate included), 4 map entries... counted from the fixture itself.
        let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
        let mut expected = 0;
        for (k, v) in fixture.as_object().unwrap() {
            expected += match (k.as_str(), v) {
                ("rooms" | "settings", Value::Object(o)) => o.len(),
                (_, Value::Array(a)) => a.len(),
                _ => 1,
            };
        }
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM res_raw_records").await, expected as i64);
        assert_eq!(first["raw_records"]["inserted"], expected);

        // The archive opens to the fixture's exact record text, unknown keys included.
        let row = txn
            .query_one(Statement::from_string(DbBackend::Postgres, "SELECT raw_sealed AS v FROM res_raw_records WHERE collection = 'legacyEquipment' AND source_key = 'e4'"))
            .await
            .unwrap()
            .unwrap();
        let text = vault::open(row.try_get::<Value>("", "v").unwrap()).unwrap();
        let text = text.as_str().unwrap();
        assert!(FIXTURE.contains(text) && text.contains("\"extra_flag\": true"));
        assert_eq!(first["coverage"]["legacyEquipment"]["unknown"], json!({ "extra_flag": 1 }));
        assert_eq!(first["coverage"]["workOrders"]["keys"]["notes"], json!({ "present": 3, "null": 1, "absent": 0 }));
        assert_eq!(first["coverage"]["workOrders"]["keys"]["technician_names"], json!({ "present": 3, "null": 0, "absent": 1 }));

        // Every rule fired once for its fixture case.
        for rule in [
            "UnmappedZone", "UnmappedRoom", "UnresolvedAsset", "UnresolvedActivity", "OrphanTask", "IncompleteTaskUnderCompleted", "NameMatch", "MissingSupervisor",
            "StaleReminder", "DefectNote", "UnknownKey", "UnknownCollection", "BadTimestamp", "Duplicate",
        ] {
            let n = scalar(&txn, &format!("SELECT COUNT(*) AS n FROM res_review_items WHERE rule = '{rule}'")).await;
            assert!(n >= 1, "{rule} was not raised");
        }
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM res_review_items WHERE rule = 'DefectNote' AND source_key = 'w1'").await, 1);
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM res_review_items WHERE rule = 'IncompleteTaskUnderCompleted' AND source_key = 't3'").await, 1);
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM res_review_items WHERE rule = 'StaleReminder' AND source_key = 'r2'").await, 1);
        // The placeholder zone, and the status of the completed order.
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM res_zones WHERE source_id = 'ghost_zone' AND historical AND name = 'Historical zone ghost_zone'").await, 1);
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM res_work_orders WHERE source_id = 'w1' AND import_status = 'historical_completed'").await, 1);
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM res_work_orders WHERE import_status = 'historical_open'").await, 1);
        // Links that resolve are real; links that do not are NULL.
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM res_work_order_tasks WHERE source_id = 't5' AND work_order_id IS NULL").await, 1);
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM res_work_order_tasks WHERE source_id = 't6' AND equipment_id IS NULL AND equipment_source_id = 'e404'").await, 1);
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM res_access_requests WHERE guard_id IS NOT NULL").await, 3);
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM res_rooms WHERE zone_id IS NULL").await, 1);

        // No synthetic name is readable in any sealed column.
        for (table, column) in vault::RES_SEALED {
            let n = scalar(
                &txn,
                &format!("SELECT COUNT(*) AS n FROM {table} WHERE {column}::text ~ '(Tech A|Tech B|Guard B|Guard C|Guard Z|Nobody X|R-101|small leak)'"),
            )
            .await;
            assert_eq!(n, 0, "{table}.{column} holds plain text");
        }
        let verified = vault::verify(&txn).await.unwrap();
        assert!(verified["res_people.name_sealed"]["opened"].as_u64().unwrap() >= 4);
        assert_eq!(verified["res_people.name_sealed"]["failed"], 0);
        assert_eq!(vault::plain_counts(&txn).await.unwrap()["residential_sealed_plain"], 0);

        // A second commit of the same file inserts and updates nothing and raises nothing new.
        let second = import_in(&txn, FIXTURE.as_bytes(), "synthetic.json", &opts(true)).await.unwrap();
        for (table, c) in second["typed_tables"].as_object().unwrap() {
            assert_eq!(c["inserted"], 0, "{table}");
            assert_eq!(c["updated"], 0, "{table}");
        }
        assert_eq!(second["raw_records"]["inserted"], 0);
        for (rule, c) in second["review_items"].as_object().unwrap() {
            assert_eq!(c["new"], 0, "{rule}");
        }
        assert_eq!(scalar(&txn, "SELECT COUNT(*) AS n FROM res_raw_records").await, expected as i64);
        // The audit trail is append-only.
        assert!(txn.execute_unprepared("DELETE FROM res_audit_events").await.is_err());
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn a_refused_file_leaves_no_batch_behind() {
        let Some(db) = crate::testdb::connect().await else { return };
        let before = scalar(&db, "SELECT COUNT(*) AS n FROM res_import_batches").await;
        let bad = FIXTURE.replace("\"version\": 2", "\"version\": 3");
        assert!(run(&db, bad.as_bytes(), "synthetic.json", &Options { commit: true, approved_sha256: Some(format!("{:x}", Sha256::digest(bad.as_bytes()))) }).await.is_err());
        assert!(run(&db, FIXTURE.as_bytes(), "synthetic.json", &Options { commit: true, approved_sha256: None }).await.is_err());
        assert_eq!(scalar(&db, "SELECT COUNT(*) AS n FROM res_import_batches").await, before);
    }
}
