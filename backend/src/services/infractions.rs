//! Infraction & disciplinary management (IDM, Phase 22): catalogs, cases, tagged people, findings, actions,
//! the audit trail and the repeat-threshold alerts. Statements, originals and transcriptions are in
//! `infractions_evidence`, the history, repeat monitoring and print payloads in `infractions_history`.
//!
//! - Every function checks its own permission first (default deny) and takes the caller's transaction;
//!   the routes begin it, commit it and then tell the other devices.
//! - Text that can name people is sealed (`vault`); nothing sealed ever reaches a log, and an audit summary
//!   never holds statement text.
//! - A person's finding and actions never change another person's, and nothing happens automatically:
//!   repeat counts raise a notification to review, never a penalty.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use sea_orm::{ColumnTrait, ConnectionTrait, DatabaseBackend, EntityTrait, QueryFilter, QueryResult, Statement};
use serde::Deserialize;
use serde_json::{json, Value};
use shared::infractions::*;
use shared::Permission;
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::services::{vault, workforce};
use crate::state::CurrentUser;

/// The rows a repeat count reads (alias `p` = `idm_case_people`, `c` = `idm_cases`): the same rule as `shared::infractions::counts_toward`.
pub(crate) const COUNTED: &str = "p.removed_at IS NULL AND p.role = 'Respondent' AND p.finding_status = 'Confirmed' AND c.status <> 'Dismissed'";

/// A request body of just a reason (`{ "reason": "…" }`).
#[derive(Debug, Clone, Deserialize)]
pub struct ReasonInput {
    pub reason: String,
}

pub(crate) fn st(sql: &str, values: Vec<sea_orm::Value>) -> Statement {
    Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, values)
}

/// The local calendar day (Manila), as the rest of the estate counts days.
pub(crate) fn today() -> NaiveDate {
    shared::residential::manila_today(Utc::now())
}

pub(crate) fn sealed(text: &str) -> AppResult<sea_orm::Value> {
    Ok(vault::seal(&json!(text))?.into())
}

pub(crate) fn unsealed(v: Option<Value>) -> AppResult<String> {
    Ok(match v {
        Some(v) => vault::open(v)?.as_str().unwrap_or_default().to_string(),
        None => String::new(),
    })
}

/// Trimmed text of at most `max` characters (may be empty).
pub(crate) fn clean(s: &str, max: usize, what: &str) -> AppResult<String> {
    let t = s.trim();
    if t.chars().count() > max {
        return Err(AppError::bad(format!("The {what} is too long (at most {max} characters).")));
    }
    Ok(t.to_string())
}

pub(crate) fn required(s: &str, max: usize, what: &str) -> AppResult<String> {
    let t = clean(s, max, what)?;
    if t.is_empty() {
        return Err(AppError::bad(format!("Write the {what}.")));
    }
    Ok(t)
}

pub(crate) fn stale(sent: i32, stored: i32) -> AppResult<()> {
    if sent != stored {
        return Err(AppError::Conflict("This record was changed by someone else. Reload and try again.".into()));
    }
    Ok(())
}

fn unreadable() -> AppError {
    crate::convert::unreadable("infraction record")
}

pub(crate) fn parsed<T>(r: &QueryResult, col: &str, parse: fn(&str) -> Option<T>) -> AppResult<T> {
    parse(&r.try_get::<String>("", col)?).ok_or_else(unreadable)
}

fn parsed_opt<T>(r: &QueryResult, col: &str, parse: fn(&str) -> Option<T>) -> AppResult<Option<T>> {
    r.try_get::<Option<String>>("", col)?.map(|s| parse(&s).ok_or_else(unreadable)).transpose()
}

/// A list of ids for `WHERE x IN (SELECT jsonb_array_elements_text($n::jsonb)::uuid)` (no array bind in this build).
pub(crate) fn id_list(ids: impl IntoIterator<Item = Uuid>) -> sea_orm::Value {
    json!(ids.into_iter().collect::<Vec<_>>()).into()
}

pub(crate) const IN_LIST: &str = "SELECT jsonb_array_elements_text($1::jsonb)::uuid";

// ---- the audit trail ----

pub(crate) struct Entry<'a> {
    pub case: Option<Uuid>,
    pub entity: &'a str,
    pub id: Option<Uuid>,
    pub action: &'a str,
    /// What happened, never statement text.
    pub summary: String,
    pub reason: &'a str,
}

pub(crate) async fn audit(db: &impl ConnectionTrait, me: &CurrentUser, e: Entry<'_>) -> AppResult<()> {
    db.execute(st(
        "INSERT INTO idm_audit_events (actor, case_id, entity_type, entity_id, action, summary_sealed, reason_sealed) VALUES ($1, $2, $3, $4, $5, $6, $7)",
        vec![me.0.id.into(), e.case.into(), e.entity.into(), e.id.into(), e.action.into(), sealed(&e.summary)?, sealed(e.reason)?],
    ))
    .await?;
    Ok(())
}

/// `GET /infractions/cases/{id}/audit` (View): newest first, unsealed.
pub async fn audit_trail(db: &impl ConnectionTrait, me: &CurrentUser, case: Uuid) -> AppResult<Vec<AuditRow>> {
    me.require(Permission::ViewInfractions)?;
    lock_case(db, case, false).await?;
    let rows = db
        .query_all(st(
            "SELECT e.id, e.at, COALESCE(u.name, '') AS actor, e.entity_type, e.action, e.summary_sealed, e.reason_sealed \
             FROM idm_audit_events e LEFT JOIN users u ON u.id = e.actor WHERE e.case_id = $1 ORDER BY e.seq DESC LIMIT 1000",
            vec![case.into()],
        ))
        .await?;
    rows.iter()
        .map(|r| {
            Ok(AuditRow {
                id: r.try_get("", "id")?,
                at: r.try_get("", "at")?,
                actor: r.try_get("", "actor")?,
                entity_type: r.try_get("", "entity_type")?,
                action: r.try_get("", "action")?,
                summary: unsealed(r.try_get("", "summary_sealed")?)?,
                reason: unsealed(r.try_get("", "reason_sealed")?)?,
            })
        })
        .collect()
}

// ---- people, as the personnel module knows them ----

#[derive(Debug, Clone, Default)]
pub(crate) struct Who {
    pub a_number: String,
    pub name: String,
    pub department: String,
}

impl Who {
    /// The name to show: the person's own, or their A-number when the record has none.
    pub fn display(&self) -> String {
        if self.name.is_empty() { self.a_number.clone() } else { self.name.clone() }
    }
}

/// The people still in the workforce among `ids` (names and A-numbers live in the sealed profile).
pub(crate) async fn who_is(db: &impl ConnectionTrait, ids: &HashSet<Uuid>) -> AppResult<HashMap<Uuid, Who>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(workforce::list_people(db)
        .await?
        .iter()
        .filter(|p| ids.contains(&p.id()))
        .map(|p| {
            let w = p.worker();
            (w.id, Who { a_number: w.a_number, name: w.name, department: w.department })
        })
        .collect())
}

/// The copy of the person kept on the case row, for when they are no longer in the workforce.
pub(crate) fn snapshot(v: Option<Value>) -> Who {
    let v = v.and_then(|v| vault::open(v).ok()).unwrap_or_default();
    let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    Who { a_number: s("a_number"), name: s("name"), department: s("department") }
}

fn person_copy(w: &Who) -> AppResult<sea_orm::Value> {
    Ok(vault::seal(&json!({ "a_number": w.a_number, "name": w.name, "department": w.department }))?.into())
}

/// `GET /infractions/people?q=` (Record): up to 20 people by name or A-number, never archived ones.
/// Matching is a case-insensitive "contains" done on the decrypted profile (the table's own columns are blank), so `%` and `_` are plain characters.
/// Not limited to the caller's zones: cases are not zone records, and the grant is explicit (see the phase report).
pub async fn search_people(db: &impl ConnectionTrait, me: &CurrentUser, q: &str) -> AppResult<Vec<WorkerHit>> {
    me.require(Permission::RecordInfractions)?;
    let needle = q.trim().to_lowercase();
    if needle.chars().count() < 2 {
        return Ok(vec![]);
    }
    let mut hits: Vec<WorkerHit> = workforce::list_people(db)
        .await?
        .iter()
        .map(|p| p.worker())
        .filter(|w| !w.archived && (w.name.to_lowercase().contains(&needle) || w.a_number.to_lowercase().contains(&needle)))
        .map(|w| WorkerHit { id: w.id, a_number: w.a_number, name: w.name, department: w.department })
        .collect();
    hits.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
    hits.truncate(20);
    Ok(hits)
}

// ---- catalogs ----

/// `GET /infractions/catalogs` (View or ManageInfractionSettings): everything, retired entries too.
pub async fn catalogs(db: &impl ConnectionTrait, me: &CurrentUser) -> AppResult<Catalogs> {
    if me.require(Permission::ViewInfractions).is_err() {
        me.require(Permission::ManageInfractionSettings)?;
    }
    let categories = db
        .query_all(st("SELECT id, name, description, default_severity, active FROM idm_categories ORDER BY lower(name), id", vec![]))
        .await?
        .iter()
        .map(|r| Ok(Category { id: r.try_get("", "id")?, name: r.try_get("", "name")?, description: r.try_get("", "description")?, default_severity: parsed(r, "default_severity", Severity::parse)?, active: r.try_get("", "active")? }))
        .collect::<AppResult<_>>()?;
    let action_types = db
        .query_all(st("SELECT id, name, description, active FROM idm_action_types ORDER BY lower(name), id", vec![]))
        .await?
        .iter()
        .map(|r| Ok(ActionType { id: r.try_get("", "id")?, name: r.try_get("", "name")?, description: r.try_get("", "description")?, active: r.try_get("", "active")? }))
        .collect::<AppResult<_>>()?;
    let thresholds = db
        .query_all(st("SELECT id, label, window_days, min_cases, active FROM idm_thresholds ORDER BY window_days, min_cases", vec![]))
        .await?
        .iter()
        .map(|r| Ok(Threshold { id: r.try_get("", "id")?, label: r.try_get("", "label")?, window_days: i64::from(r.try_get::<i32>("", "window_days")?), min_cases: i64::from(r.try_get::<i32>("", "min_cases")?), active: r.try_get("", "active")? }))
        .collect::<AppResult<_>>()?;
    Ok(Catalogs { categories, action_types, thresholds })
}

/// `POST/PUT /infractions/categories[/{id}]` (ManageInfractionSettings). Nothing is deleted: retire an entry with `active: false`.
pub async fn save_category(db: &impl ConnectionTrait, me: &CurrentUser, id: Option<Uuid>, i: &CategoryInput) -> AppResult<Category> {
    me.require(Permission::ManageInfractionSettings)?;
    let name = required(&i.name, 120, "name")?;
    let description = clean(&i.description, 1_000, "description")?;
    if db.query_one(st("SELECT 1 AS x FROM idm_categories WHERE lower(name) = lower($1) AND ($2::uuid IS NULL OR id <> $2)", vec![name.clone().into(), id.into()])).await?.is_some() {
        return Err(AppError::Conflict("A category with that name already exists.".into()));
    }
    let values = vec![name.clone().into(), description.into(), i.default_severity.as_str().into(), i.active.into()];
    let row = match id {
        None => db.query_one(st("INSERT INTO idm_categories (name, description, default_severity, active) VALUES ($1, $2, $3, $4) RETURNING id", values)).await?,
        Some(id) => {
            let mut v = vec![id.into()];
            v.extend(values);
            db.query_one(st("UPDATE idm_categories SET name = $2, description = $3, default_severity = $4, active = $5, updated_at = now() WHERE id = $1 RETURNING id", v)).await?
        }
    }
    .ok_or_else(|| AppError::not_found("category"))?;
    let new_id: Uuid = row.try_get("", "id")?;
    audit(db, me, Entry { case: None, entity: "category", id: Some(new_id), action: if id.is_some() { "updated" } else { "created" }, summary: format!("Category {name}"), reason: "" }).await?;
    Ok(Category { id: new_id, name, description: i.description.trim().to_string(), default_severity: i.default_severity, active: i.active })
}

/// `POST/PUT /infractions/action-types[/{id}]` (ManageInfractionSettings).
pub async fn save_action_type(db: &impl ConnectionTrait, me: &CurrentUser, id: Option<Uuid>, i: &ActionTypeInput) -> AppResult<ActionType> {
    me.require(Permission::ManageInfractionSettings)?;
    let name = required(&i.name, 120, "name")?;
    let description = clean(&i.description, 1_000, "description")?;
    if db.query_one(st("SELECT 1 AS x FROM idm_action_types WHERE lower(name) = lower($1) AND ($2::uuid IS NULL OR id <> $2)", vec![name.clone().into(), id.into()])).await?.is_some() {
        return Err(AppError::Conflict("An action type with that name already exists.".into()));
    }
    let values = vec![name.clone().into(), description.clone().into(), i.active.into()];
    let row = match id {
        None => db.query_one(st("INSERT INTO idm_action_types (name, description, active) VALUES ($1, $2, $3) RETURNING id", values)).await?,
        Some(id) => {
            let mut v = vec![id.into()];
            v.extend(values);
            db.query_one(st("UPDATE idm_action_types SET name = $2, description = $3, active = $4, updated_at = now() WHERE id = $1 RETURNING id", v)).await?
        }
    }
    .ok_or_else(|| AppError::not_found("action type"))?;
    let new_id: Uuid = row.try_get("", "id")?;
    audit(db, me, Entry { case: None, entity: "action type", id: Some(new_id), action: if id.is_some() { "updated" } else { "created" }, summary: format!("Action type {name}"), reason: "" }).await?;
    Ok(ActionType { id: new_id, name, description, active: i.active })
}

/// `POST/PUT /infractions/thresholds[/{id}]` (ManageInfractionSettings): `window_days` in `WINDOWS`, `min_cases` at least 1.
/// A new or changed threshold re-reads who has reached it, silently: nobody is notified for what was already true.
pub async fn save_threshold(db: &impl ConnectionTrait, me: &CurrentUser, id: Option<Uuid>, i: &ThresholdInput) -> AppResult<Threshold> {
    me.require(Permission::ManageInfractionSettings)?;
    let label = required(&i.label, 120, "label")?;
    if !WINDOWS.contains(&i.window_days) {
        return Err(AppError::bad("The window must be 30, 90, 180 or 365 days."));
    }
    if i.min_cases < 1 || i.min_cases > 1_000 {
        return Err(AppError::bad("The number of cases must be at least 1."));
    }
    if db
        .query_one(st("SELECT 1 AS x FROM idm_thresholds WHERE window_days = $1 AND min_cases = $2 AND ($3::uuid IS NULL OR id <> $3)", vec![(i.window_days as i32).into(), (i.min_cases as i32).into(), id.into()]))
        .await?
        .is_some()
    {
        return Err(AppError::Conflict("There is already a threshold for that window and number of cases.".into()));
    }
    let values = vec![label.clone().into(), (i.window_days as i32).into(), (i.min_cases as i32).into(), i.active.into()];
    let row = match id {
        None => db.query_one(st("INSERT INTO idm_thresholds (label, window_days, min_cases, active) VALUES ($1, $2, $3, $4) RETURNING id", values)).await?,
        Some(id) => {
            let mut v = vec![id.into()];
            v.extend(values);
            db.query_one(st("UPDATE idm_thresholds SET label = $2, window_days = $3, min_cases = $4, active = $5, updated_at = now() WHERE id = $1 RETURNING id", v)).await?
        }
    }
    .ok_or_else(|| AppError::not_found("threshold"))?;
    let new_id: Uuid = row.try_get("", "id")?;
    resync_marks(db, new_id, i.active, i.window_days, i.min_cases).await?;
    audit(db, me, Entry { case: None, entity: "threshold", id: Some(new_id), action: if id.is_some() { "updated" } else { "created" }, summary: format!("Threshold {label}: {} cases in {} days", i.min_cases, i.window_days), reason: "" }).await?;
    Ok(Threshold { id: new_id, label, window_days: i.window_days, min_cases: i.min_cases, active: i.active })
}

// ---- repeat thresholds: one mark per person and threshold while it stays reached ----

/// Distinct confirmed cases per window for one person (the order of `WINDOWS`), by the rule of `counts_toward`.
pub(crate) async fn counts_for(db: &impl ConnectionTrait, worker: Uuid, today: NaiveDate) -> AppResult<[i64; 4]> {
    let mut values: Vec<sea_orm::Value> = vec![worker.into()];
    values.extend(WINDOWS.iter().map(|d| window_start(today, *d).into()));
    values.push(today.into());
    let row = db
        .query_one(st(
            &format!(
                "SELECT count(DISTINCT p.case_id) FILTER (WHERE c.incident_date >= $2) AS w0, count(DISTINCT p.case_id) FILTER (WHERE c.incident_date >= $3) AS w1, \
                 count(DISTINCT p.case_id) FILTER (WHERE c.incident_date >= $4) AS w2, count(DISTINCT p.case_id) FILTER (WHERE c.incident_date >= $5) AS w3 \
                 FROM idm_case_people p JOIN idm_cases c ON c.id = p.case_id WHERE p.worker_id = $1 AND {COUNTED} AND c.incident_date >= $5 AND c.incident_date <= $6"
            ),
            values,
        ))
        .await?
        .ok_or_else(unreadable)?;
    Ok([row.try_get("", "w0")?, row.try_get("", "w1")?, row.try_get("", "w2")?, row.try_get("", "w3")?])
}

/// After a threshold changed: the marks are exactly the people who have reached it now (nobody is told).
async fn resync_marks(db: &impl ConnectionTrait, threshold: Uuid, active: bool, window: i64, min: i64) -> AppResult<()> {
    db.execute(st("DELETE FROM idm_alert_marks WHERE threshold_id = $1", vec![threshold.into()])).await?;
    if active {
        let t = today();
        db.execute(st(
            &format!(
                "INSERT INTO idm_alert_marks (worker_id, threshold_id, count) SELECT p.worker_id, $1, count(DISTINCT p.case_id) FROM idm_case_people p JOIN idm_cases c ON c.id = p.case_id \
                 WHERE {COUNTED} AND c.incident_date >= $2 AND c.incident_date <= $3 GROUP BY p.worker_id HAVING count(DISTINCT p.case_id) >= $4"
            ),
            vec![threshold.into(), window_start(t, window).into(), t.into(), (min as i32).into()],
        ))
        .await?;
    }
    Ok(())
}

/// Re-reads one person's counts against every threshold. A threshold newly reached gets a mark and one notification to
/// everyone who may see repeat infractions (no name, no case); one no longer reached loses its mark; one still reached is left alone.
pub(crate) async fn refresh_marks(db: &impl ConnectionTrait, worker: Uuid) -> AppResult<()> {
    let thresholds = db.query_all(st("SELECT id, window_days, min_cases, active FROM idm_thresholds", vec![])).await?;
    if thresholds.is_empty() {
        return Ok(());
    }
    let counts = counts_for(db, worker, today()).await?;
    let mut newly = false;
    for t in &thresholds {
        let (id, window, min): (Uuid, i32, i32) = (t.try_get("", "id")?, t.try_get("", "window_days")?, t.try_get("", "min_cases")?);
        let n = WINDOWS.iter().position(|w| *w == i64::from(window)).map_or(0, |i| counts[i]);
        if t.try_get::<bool>("", "active")? && n >= i64::from(min) {
            let row = db
                .query_one(st(
                    "INSERT INTO idm_alert_marks (worker_id, threshold_id, count) VALUES ($1, $2, $3) ON CONFLICT (worker_id, threshold_id) DO UPDATE SET count = EXCLUDED.count RETURNING (xmax = 0) AS inserted",
                    vec![worker.into(), id.into(), (n as i32).into()],
                ))
                .await?
                .ok_or_else(unreadable)?;
            newly |= row.try_get::<bool>("", "inserted")?;
        } else {
            db.execute(st("DELETE FROM idm_alert_marks WHERE worker_id = $1 AND threshold_id = $2", vec![worker.into(), id.into()])).await?;
        }
    }
    if newly {
        let users = crate::entities::user::Entity::find().filter(crate::entities::user::Column::IsActive.eq(true)).all(db).await?;
        for u in users.into_iter().filter_map(crate::convert::user).filter(|u| u.can(Permission::ViewRepeatInfractions)) {
            crate::services::personal_notice(db, &u, "Repeat-infraction threshold reached".into(), "A repeat-infraction threshold was reached. Open Infractions \u{2192} Repeat to review.".into()).await?;
        }
    }
    Ok(())
}

/// The nightly re-check: everyone holding a mark is re-read, so a count that ages out of its window loses its mark
/// without waiting for that person's next change (counts only grow through writes, which refresh at once). Returns how many.
pub async fn recheck_marks(db: &impl ConnectionTrait) -> AppResult<usize> {
    let rows = db.query_all(st("SELECT DISTINCT worker_id FROM idm_alert_marks", vec![])).await?;
    for r in &rows {
        refresh_marks(db, r.try_get("", "worker_id")?).await?;
    }
    Ok(rows.len())
}

/// The respondents of a case, when something about the case (its date or status) moves their counts.
async fn refresh_case(db: &impl ConnectionTrait, case: Uuid) -> AppResult<()> {
    let rows = db.query_all(st("SELECT DISTINCT worker_id FROM idm_case_people WHERE case_id = $1 AND role = 'Respondent' AND removed_at IS NULL", vec![case.into()])).await?;
    for r in rows {
        refresh_marks(db, r.try_get("", "worker_id")?).await?;
    }
    Ok(())
}

// ---- cases ----

struct Locked {
    status: CaseStatus,
    version: i32,
    archived: bool,
}

/// The case's state, locked for the rest of the transaction when `lock`. 404 when it doesn't exist.
async fn lock_case(db: &impl ConnectionTrait, id: Uuid, lock: bool) -> AppResult<Locked> {
    let r = db
        .query_one(st(&format!("SELECT status, version, archived FROM idm_cases WHERE id = $1{}", if lock { " FOR UPDATE" } else { "" }), vec![id.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("case"))?;
    Ok(Locked { status: parsed(&r, "status", CaseStatus::parse)?, version: r.try_get("", "version")?, archived: r.try_get("", "archived")? })
}

/// Edits, tags, findings, statements and files happen on an open case only.
pub(crate) fn need_open(l: &CaseStatus, archived: bool) -> AppResult<()> {
    if !l.is_open() {
        return Err(AppError::Conflict(format!("This case is {}. Reopen it before changing it.", l.label().to_lowercase())));
    }
    if archived {
        return Err(AppError::Conflict("This case is archived.".into()));
    }
    Ok(())
}

/// The open case a write goes to (locked), for the evidence module too.
pub(crate) async fn open_case(db: &impl ConnectionTrait, id: Uuid) -> AppResult<()> {
    let l = lock_case(db, id, true).await?;
    need_open(&l.status, l.archived)
}

struct CaseChecked {
    location: String,
    reporter: String,
    description: String,
    remarks: String,
}

fn check_case(i: &CaseInput) -> AppResult<CaseChecked> {
    let today = today();
    if i.incident_date > today || i.reported_date > today {
        return Err(AppError::bad("The incident and report dates can't be in the future."));
    }
    if i.reported_date < i.incident_date {
        return Err(AppError::bad("The case can't be reported before the incident happened."));
    }
    Ok(CaseChecked {
        location: clean(&i.location, 200, "location")?,
        reporter: clean(&i.reporter, 200, "reporter")?,
        description: clean(&i.description, MAX_DESCRIPTION, "description")?,
        remarks: clean(&i.remarks, MAX_DESCRIPTION, "remarks")?,
    })
}

/// A reference like `IDM-2026-0007`, numbered per year of the report date, taken inside the case's transaction.
async fn next_reference(db: &impl ConnectionTrait, year: i32) -> AppResult<String> {
    let r = db
        .query_one(st("INSERT INTO idm_reference_counters (year, last) VALUES ($1, 1) ON CONFLICT (year) DO UPDATE SET last = idm_reference_counters.last + 1 RETURNING last", vec![year.into()]))
        .await?
        .ok_or_else(unreadable)?;
    Ok(format!("IDM-{year}-{:04}", r.try_get::<i32>("", "last")?))
}

/// `POST /infractions/cases` (Record): a new case, Reported.
pub async fn create_case(db: &impl ConnectionTrait, me: &CurrentUser, i: &CaseInput) -> AppResult<CaseDetail> {
    me.require(Permission::RecordInfractions)?;
    let c = check_case(i)?;
    let active: bool = db
        .query_one(st("SELECT active FROM idm_categories WHERE id = $1", vec![i.category_id.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("category"))?
        .try_get("", "active")?;
    if !active {
        return Err(AppError::bad("That category is retired. Choose an active one."));
    }
    let reference = next_reference(db, chrono::Datelike::year(&i.reported_date)).await?;
    let id: Uuid = db
        .query_one(st(
            "INSERT INTO idm_cases (reference, incident_date, reported_date, location, category_id, severity, reporter, description_sealed, remarks_sealed, status, created_by) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'Reported', $10) RETURNING id",
            vec![reference.clone().into(), i.incident_date.into(), i.reported_date.into(), c.location.into(), i.category_id.into(), i.severity.as_str().into(), c.reporter.into(), sealed(&c.description)?, sealed(&c.remarks)?, me.0.id.into()],
        ))
        .await?
        .ok_or_else(unreadable)?
        .try_get("", "id")?;
    audit(db, me, Entry { case: Some(id), entity: "case", id: Some(id), action: "created", summary: format!("Opened case {reference}"), reason: "" }).await?;
    load_detail(db, id, me.0.can(Permission::ViewInfractionEvidence)).await
}

/// `GET /infractions/cases/{id}` (View).
pub async fn get_case(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid) -> AppResult<CaseDetail> {
    me.require(Permission::ViewInfractions)?;
    load_detail(db, id, me.0.can(Permission::ViewInfractionEvidence)).await
}

/// `PUT /infractions/cases/{id}` (Record): only while the case is open, with the version the person saw.
pub async fn update_case(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, u: &CaseUpdate) -> AppResult<CaseDetail> {
    me.require(Permission::RecordInfractions)?;
    let l = lock_case(db, id, true).await?;
    need_open(&l.status, l.archived)?;
    stale(u.version, l.version)?;
    let i = &u.input;
    let c = check_case(i)?;
    let old = load_detail(db, id, false).await?;
    if i.category_id != old.category_id {
        let active: bool = db.query_one(st("SELECT active FROM idm_categories WHERE id = $1", vec![i.category_id.into()])).await?.ok_or_else(|| AppError::not_found("category"))?.try_get("", "active")?;
        if !active {
            return Err(AppError::bad("That category is retired. Choose an active one."));
        }
    }
    // The reference keeps the year it was numbered in; only the dates, text and category move.
    db.execute(st(
        "UPDATE idm_cases SET incident_date = $2, reported_date = $3, location = $4, category_id = $5, severity = $6, reporter = $7, description_sealed = $8, remarks_sealed = $9, version = version + 1, updated_at = now() WHERE id = $1",
        vec![id.into(), i.incident_date.into(), i.reported_date.into(), c.location.clone().into(), i.category_id.into(), i.severity.as_str().into(), c.reporter.clone().into(), sealed(&c.description)?, sealed(&c.remarks)?],
    ))
    .await?;
    let changed: Vec<&str> = [
        ("incident date", old.incident_date != i.incident_date),
        ("report date", old.reported_date != i.reported_date),
        ("location", old.location != c.location),
        ("category", old.category_id != i.category_id),
        ("severity", old.severity != i.severity),
        ("reporter", old.reporter != c.reporter),
        ("description", old.description != c.description),
        ("remarks", old.remarks != c.remarks),
    ]
    .iter()
    .filter(|(_, d)| *d)
    .map(|(n, _)| *n)
    .collect();
    audit(db, me, Entry { case: Some(id), entity: "case", id: Some(id), action: "updated", summary: format!("Changed: {}", if changed.is_empty() { "nothing".to_string() } else { changed.join(", ") }), reason: "" }).await?;
    if old.incident_date != i.incident_date {
        refresh_case(db, id).await?;
    }
    load_detail(db, id, me.0.can(Permission::ViewInfractionEvidence)).await
}

/// `POST /infractions/cases/{id}/transition` (Record; DecideFindings to dismiss or reopen).
pub async fn transition(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, t: &TransitionInput) -> AppResult<CaseDetail> {
    if !me.0.can(Permission::DecideFindings) {
        me.require(Permission::RecordInfractions)?; // no grant at all is refused before the case is even looked up
    }
    let l = lock_case(db, id, true).await?;
    me.require(if l.status.is_decision(t.to) { Permission::DecideFindings } else { Permission::RecordInfractions })?;
    stale(t.version, l.version)?;
    if l.archived {
        return Err(AppError::Conflict("This case is archived. Unarchive it first.".into()));
    }
    if !l.status.next().contains(&t.to) {
        return Err(AppError::Conflict(format!("A case that is {} can't move to {}.", l.status.label().to_lowercase(), t.to.label().to_lowercase())));
    }
    let reason = if l.status.needs_reason(t.to) { required(&t.reason, MAX_REASON, "reason")? } else { clean(&t.reason, MAX_REASON, "reason")? };
    let detail = load_detail(db, id, false).await?;
    if let Some(why) = transition_blocker(t.to, &detail.outcomes()) {
        return Err(AppError::Conflict(why.to_string()));
    }
    db.execute(st("UPDATE idm_cases SET status = $2, version = version + 1, updated_at = now() WHERE id = $1", vec![id.into(), t.to.as_str().into()])).await?;
    audit(db, me, Entry { case: Some(id), entity: "case", id: Some(id), action: "moved", summary: format!("{} \u{2192} {}", l.status.label(), t.to.label()), reason: &reason }).await?;
    // Dismissing or reopening changes who counts.
    if t.to == CaseStatus::Dismissed || l.status == CaseStatus::Dismissed {
        refresh_case(db, id).await?;
    }
    load_detail(db, id, me.0.can(Permission::ViewInfractionEvidence)).await
}

/// `POST /infractions/cases/{id}/archive` (Record): a closed or dismissed case leaves the list; nothing is erased.
pub async fn archive(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, a: &ArchiveInput) -> AppResult<CaseDetail> {
    me.require(Permission::RecordInfractions)?;
    let l = lock_case(db, id, true).await?;
    stale(a.version, l.version)?;
    let reason = required(&a.reason, MAX_REASON, "reason")?;
    if a.archived && l.status.is_open() {
        return Err(AppError::Conflict("Only a closed or dismissed case can be archived.".into()));
    }
    if a.archived == l.archived {
        return Err(AppError::Conflict(format!("The case is already {}.", if l.archived { "archived" } else { "in the list" })));
    }
    db.execute(st(
        "UPDATE idm_cases SET archived = $2, archived_at = CASE WHEN $2 THEN now() ELSE NULL END, version = version + 1, updated_at = now() WHERE id = $1",
        vec![id.into(), a.archived.into()],
    ))
    .await?;
    audit(db, me, Entry { case: Some(id), entity: "case", id: Some(id), action: if a.archived { "archived" } else { "unarchived" }, summary: "Changed whether the case is archived".into(), reason: &reason }).await?;
    load_detail(db, id, me.0.can(Permission::ViewInfractionEvidence)).await
}

/// `GET /infractions/cases` (View): one page, newest incident first. The respondents of the page come in one more query.
pub async fn list_cases(db: &impl ConnectionTrait, me: &CurrentUser, q: &CaseQuery) -> AppResult<CasePage> {
    me.require(Permission::ViewInfractions)?;
    let mut w: Vec<String> = vec!["c.archived = $1".into()];
    let mut v: Vec<sea_orm::Value> = vec![q.archived.unwrap_or(false).into()];
    macro_rules! cond {
        ($c:literal, $val:expr) => {{
            v.push($val.into());
            w.push(format!($c, v.len()));
        }};
    }
    if let Some(s) = q.status {
        cond!("c.status = ${}", s.as_str());
    }
    if let Some(g) = q.category_id {
        cond!("c.category_id = ${}", g);
    }
    if let Some(s) = q.severity {
        cond!("c.severity = ${}", s.as_str());
    }
    if let Some(d) = q.from {
        cond!("c.incident_date >= ${}", d);
    }
    if let Some(d) = q.to {
        cond!("c.incident_date <= ${}", d);
    }
    if let Some(x) = q.worker_id {
        cond!("EXISTS (SELECT 1 FROM idm_case_people p WHERE p.case_id = c.id AND p.removed_at IS NULL AND p.worker_id = ${})", x);
    }
    if let Some(text) = q.q.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        let needle = text.to_lowercase();
        let ids: Vec<Uuid> = workforce::list_people(db)
            .await?
            .iter()
            .map(|p| p.worker())
            .filter(|w| w.name.to_lowercase().contains(&needle) || w.a_number.to_lowercase().contains(&needle))
            .map(|w| w.id)
            .collect();
        let pattern = format!("%{}%", text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        v.push(pattern.into());
        let a = v.len();
        v.push(id_list(ids));
        let b = v.len();
        w.push(format!(
            "(c.reference ILIKE ${a} OR c.location ILIKE ${a} OR EXISTS (SELECT 1 FROM idm_case_people p WHERE p.case_id = c.id AND p.removed_at IS NULL AND p.worker_id IN (SELECT jsonb_array_elements_text(${b}::jsonb)::uuid)))"
        ));
    }
    let filter = w.join(" AND ");
    let page = q.page.unwrap_or(1).max(1);
    let total: i64 = db.query_one(st(&format!("SELECT count(*) AS n FROM idm_cases c WHERE {filter}"), v.clone())).await?.ok_or_else(unreadable)?.try_get("", "n")?;
    let rows = db
        .query_all(st(
            &format!(
                "SELECT c.id, c.reference, c.incident_date, c.reported_date, c.location, g.name AS category, c.severity, c.status, c.archived, c.updated_at, \
                 (SELECT count(*) FROM idm_case_people p WHERE p.case_id = c.id AND p.removed_at IS NULL) AS people \
                 FROM idm_cases c JOIN idm_categories g ON g.id = c.category_id WHERE {filter} ORDER BY c.incident_date DESC, c.created_at DESC, c.id LIMIT {PAGE_SIZE} OFFSET {}",
                (page - 1) * PAGE_SIZE
            ),
            v,
        ))
        .await?;
    let ids: Vec<Uuid> = rows.iter().map(|r| r.try_get("", "id")).collect::<Result<_, _>>()?;
    let respondents = db
        .query_all(st(
            &format!("SELECT case_id, worker_id, person_sealed FROM idm_case_people WHERE case_id IN ({IN_LIST}) AND role = 'Respondent' AND removed_at IS NULL ORDER BY created_at, id"),
            vec![id_list(ids)],
        ))
        .await?;
    let live = who_is(db, &respondents.iter().map(|r| r.try_get("", "worker_id")).collect::<Result<_, _>>()?).await?;
    let mut by_case: HashMap<Uuid, Vec<String>> = HashMap::new();
    for r in &respondents {
        let who = live.get(&r.try_get::<Uuid>("", "worker_id")?).cloned().unwrap_or_else(|| snapshot(r.try_get("", "person_sealed").ok()));
        by_case.entry(r.try_get("", "case_id")?).or_default().push(who.display());
    }
    let rows = rows
        .iter()
        .map(|r| {
            let id: Uuid = r.try_get("", "id")?;
            Ok(CaseRow {
                id,
                reference: r.try_get("", "reference")?,
                incident_date: r.try_get("", "incident_date")?,
                reported_date: r.try_get("", "reported_date")?,
                location: r.try_get("", "location")?,
                category: r.try_get("", "category")?,
                severity: parsed(r, "severity", Severity::parse)?,
                status: parsed(r, "status", CaseStatus::parse)?,
                respondents: by_case.remove(&id).unwrap_or_default(),
                people_count: r.try_get("", "people")?,
                archived: r.try_get("", "archived")?,
                updated_at: r.try_get("", "updated_at")?,
            })
        })
        .collect::<AppResult<Vec<_>>>()?;
    Ok(CasePage { rows, total: total as u64, page, page_size: PAGE_SIZE })
}

/// A case with its people, their findings and actions (and the statements, with `evidence`), in a fixed number of queries.
pub(crate) async fn load_detail(db: &impl ConnectionTrait, id: Uuid, evidence: bool) -> AppResult<CaseDetail> {
    let c = db
        .query_one(st(
            "SELECT c.id, c.reference, c.incident_date, c.reported_date, c.location, c.category_id, g.name AS category, g.active AS category_active, c.severity, c.reporter, \
             c.description_sealed, c.remarks_sealed, c.status, c.archived, c.version, COALESCE(u.name, '') AS created_by, c.created_at, c.updated_at \
             FROM idm_cases c JOIN idm_categories g ON g.id = c.category_id LEFT JOIN users u ON u.id = c.created_by WHERE c.id = $1",
            vec![id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("case"))?;
    let people = db
        .query_all(st("SELECT id, worker_id, person_sealed, role FROM idm_case_people WHERE case_id = $1 AND removed_at IS NULL ORDER BY created_at, id", vec![id.into()]))
        .await?;
    let findings = db
        .query_all(st(
            "SELECT f.case_person_id, f.status, f.reason_sealed, COALESCE(u.name, '') AS decided_by, f.decided_at FROM idm_findings f JOIN idm_case_people p ON p.id = f.case_person_id \
             LEFT JOIN users u ON u.id = f.decided_by WHERE p.case_id = $1 ORDER BY f.seq",
            vec![id.into()],
        ))
        .await?;
    let actions = db
        .query_all(st(
            "SELECT a.id, a.case_person_id, a.action_type_id, t.name AS action_type, a.status, a.reason_sealed, a.effective_from, a.effective_to, COALESCE(pu.name, '') AS proposed_by, a.proposed_by AS proposed_by_id, \
             a.proposed_at, du.name AS decided_by, a.decided_at, a.step_reason_sealed, a.implemented_at, a.completed_at, a.version \
             FROM idm_actions a JOIN idm_case_people p ON p.id = a.case_person_id JOIN idm_action_types t ON t.id = a.action_type_id \
             LEFT JOIN users pu ON pu.id = a.proposed_by LEFT JOIN users du ON du.id = a.decided_by WHERE p.case_id = $1 ORDER BY a.proposed_at, a.id",
            vec![id.into()],
        ))
        .await?;
    let live = who_is(db, &people.iter().map(|r| r.try_get("", "worker_id")).collect::<Result<_, _>>()?).await?;
    let mut history: HashMap<Uuid, Vec<Finding>> = HashMap::new();
    for r in &findings {
        history.entry(r.try_get("", "case_person_id")?).or_default().push(Finding {
            status: parsed(r, "status", FindingStatus::parse)?,
            reason: unsealed(r.try_get("", "reason_sealed")?)?,
            decided_by: r.try_get("", "decided_by")?,
            decided_at: r.try_get("", "decided_at")?,
        });
    }
    let mut by_person: HashMap<Uuid, Vec<Action>> = HashMap::new();
    for r in &actions {
        by_person.entry(r.try_get("", "case_person_id")?).or_default().push(Action {
            id: r.try_get("", "id")?,
            action_type_id: r.try_get("", "action_type_id")?,
            action_type: r.try_get("", "action_type")?,
            status: parsed(r, "status", ActionStatus::parse)?,
            reason: unsealed(r.try_get("", "reason_sealed")?)?,
            effective_from: r.try_get("", "effective_from")?,
            effective_to: r.try_get("", "effective_to")?,
            proposed_by: r.try_get("", "proposed_by")?,
            proposed_by_id: r.try_get("", "proposed_by_id")?,
            proposed_at: r.try_get("", "proposed_at")?,
            decided_by: r.try_get("", "decided_by")?,
            decided_at: r.try_get("", "decided_at")?,
            step_reason: unsealed(r.try_get("", "step_reason_sealed")?)?,
            implemented_at: r.try_get("", "implemented_at")?,
            completed_at: r.try_get("", "completed_at")?,
            version: r.try_get("", "version")?,
        });
    }
    let people = people
        .iter()
        .map(|r| {
            let pid: Uuid = r.try_get("", "id")?;
            let worker: Uuid = r.try_get("", "worker_id")?;
            let role = parsed(r, "role", PersonRole::parse)?;
            let who = live.get(&worker).cloned().unwrap_or_else(|| snapshot(r.try_get("", "person_sealed").ok()));
            // Findings and actions belong to respondents; a person moved to another role keeps them in the history only.
            let respondent = role == PersonRole::Respondent;
            let finding_history = if respondent { history.remove(&pid).unwrap_or_default() } else { vec![] };
            Ok(CasePerson {
                id: pid,
                worker_id: worker,
                a_number: who.a_number,
                name: who.name,
                role,
                finding: finding_history.last().cloned(),
                finding_history,
                actions: if respondent { by_person.remove(&pid).unwrap_or_default() } else { vec![] },
            })
        })
        .collect::<AppResult<Vec<_>>>()?;
    let statements = if evidence { super::infractions_evidence::statements_of(db, id).await? } else { vec![] };
    Ok(CaseDetail {
        id,
        reference: c.try_get("", "reference")?,
        incident_date: c.try_get("", "incident_date")?,
        reported_date: c.try_get("", "reported_date")?,
        location: c.try_get("", "location")?,
        category_id: c.try_get("", "category_id")?,
        category: c.try_get("", "category")?,
        category_active: c.try_get("", "category_active")?,
        severity: parsed(&c, "severity", Severity::parse)?,
        reporter: c.try_get("", "reporter")?,
        description: unsealed(c.try_get("", "description_sealed")?)?,
        remarks: unsealed(c.try_get("", "remarks_sealed")?)?,
        status: parsed(&c, "status", CaseStatus::parse)?,
        archived: c.try_get("", "archived")?,
        version: c.try_get("", "version")?,
        created_by: c.try_get("", "created_by")?,
        created_at: c.try_get::<DateTime<Utc>>("", "created_at")?,
        updated_at: c.try_get::<DateTime<Utc>>("", "updated_at")?,
        people,
        statements,
    })
}

// ---- tagged people ----

struct Tagged {
    case: Uuid,
    worker: Uuid,
    role: PersonRole,
    finding: Option<FindingStatus>,
    status: CaseStatus,
    archived: bool,
}

/// A live tag with its case, both locked. 404 when it was removed or never existed.
async fn tagged(db: &impl ConnectionTrait, id: Uuid) -> AppResult<Tagged> {
    let r = db
        .query_one(st(
            "SELECT p.case_id, p.worker_id, p.role, p.finding_status, c.status, c.archived FROM idm_case_people p JOIN idm_cases c ON c.id = p.case_id \
             WHERE p.id = $1 AND p.removed_at IS NULL FOR UPDATE OF p, c",
            vec![id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("person on the case"))?;
    Ok(Tagged {
        case: r.try_get("", "case_id")?,
        worker: r.try_get("", "worker_id")?,
        role: parsed(&r, "role", PersonRole::parse)?,
        finding: parsed_opt(&r, "finding_status", FindingStatus::parse)?,
        status: parsed(&r, "status", CaseStatus::parse)?,
        archived: r.try_get("", "archived")?,
    })
}

fn reply(me: &CurrentUser) -> bool {
    me.0.can(Permission::ViewInfractionEvidence)
}

/// A new first finding, Pending, for a respondent with none yet (or the last one again after a role went back and forth).
async fn start_finding(db: &impl ConnectionTrait, me: &CurrentUser, person: Uuid) -> AppResult<()> {
    let last = db.query_one(st("SELECT status FROM idm_findings WHERE case_person_id = $1 ORDER BY seq DESC LIMIT 1", vec![person.into()])).await?;
    let status = match last {
        Some(r) => r.try_get::<String>("", "status")?,
        None => {
            db.execute(st("INSERT INTO idm_findings (case_person_id, status, reason_sealed, decided_by) VALUES ($1, 'Pending', $2, $3)", vec![person.into(), sealed("")?, me.0.id.into()])).await?;
            "Pending".into()
        }
    };
    db.execute(st("UPDATE idm_case_people SET finding_status = $2, finding_at = now() WHERE id = $1", vec![person.into(), status.into()])).await?;
    Ok(())
}

/// `POST /infractions/cases/{id}/people` (Record): a worker joins the case; a respondent starts with a Pending finding.
pub async fn tag_person(db: &impl ConnectionTrait, me: &CurrentUser, case: Uuid, t: &TagInput) -> AppResult<CaseDetail> {
    me.require(Permission::RecordInfractions)?;
    let l = lock_case(db, case, true).await?;
    need_open(&l.status, l.archived)?;
    let w = workforce::list_person(db, t.worker_id).await?.ok_or_else(|| AppError::not_found("person"))?.worker();
    let who = Who { a_number: w.a_number, name: w.name, department: w.department };
    if db.query_one(st("SELECT 1 AS x FROM idm_case_people WHERE case_id = $1 AND worker_id = $2 AND removed_at IS NULL", vec![case.into(), t.worker_id.into()])).await?.is_some() {
        return Err(AppError::Conflict("That person is already on this case.".into()));
    }
    let id: Uuid = db
        .query_one(st("INSERT INTO idm_case_people (case_id, worker_id, person_sealed, role) VALUES ($1, $2, $3, $4) RETURNING id", vec![case.into(), t.worker_id.into(), person_copy(&who)?, t.role.as_str().into()]))
        .await?
        .ok_or_else(unreadable)?
        .try_get("", "id")?;
    if t.role == PersonRole::Respondent {
        start_finding(db, me, id).await?;
    }
    audit(db, me, Entry { case: Some(case), entity: "person", id: Some(id), action: "tagged", summary: format!("Tagged {} as {}", if who.a_number.is_empty() { "a person" } else { &who.a_number }, t.role.label().to_lowercase()), reason: "" }).await?;
    load_detail(db, case, reply(me)).await
}

/// `PUT /infractions/case-people/{id}` (Record): change a person's role, with a reason. A respondent with a confirmed
/// finding or any action stays a respondent.
pub async fn change_role(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, c: &RoleChange) -> AppResult<CaseDetail> {
    me.require(Permission::RecordInfractions)?;
    let p = tagged(db, id).await?;
    need_open(&p.status, p.archived)?;
    let reason = required(&c.reason, MAX_REASON, "reason")?;
    if c.role == p.role {
        return Err(AppError::Conflict(format!("That person is already a {}.", p.role.label().to_lowercase())));
    }
    if p.role == PersonRole::Respondent {
        let actions: i64 = db.query_one(st("SELECT count(*) AS n FROM idm_actions WHERE case_person_id = $1", vec![id.into()])).await?.ok_or_else(unreadable)?.try_get("", "n")?;
        if p.finding == Some(FindingStatus::Confirmed) || actions > 0 {
            return Err(AppError::Conflict("A respondent with a confirmed finding or a disciplinary action can't change role.".into()));
        }
    }
    db.execute(st("UPDATE idm_case_people SET role = $2, finding_status = NULL, finding_at = NULL WHERE id = $1", vec![id.into(), c.role.as_str().into()])).await?;
    if c.role == PersonRole::Respondent {
        start_finding(db, me, id).await?;
    }
    audit(db, me, Entry { case: Some(p.case), entity: "person", id: Some(id), action: "role changed", summary: format!("{} \u{2192} {}", p.role.label(), c.role.label()), reason: &reason }).await?;
    refresh_marks(db, p.worker).await?;
    load_detail(db, p.case, reply(me)).await
}

/// `POST /infractions/case-people/{id}/remove` (Record): only a tag that never got past Pending and has no action or statement.
pub async fn remove_person(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, r: &ReasonInput) -> AppResult<CaseDetail> {
    me.require(Permission::RecordInfractions)?;
    let p = tagged(db, id).await?;
    need_open(&p.status, p.archived)?;
    let reason = required(&r.reason, MAX_REASON, "reason")?;
    let decided = !matches!(p.finding, None | Some(FindingStatus::Pending));
    let used: i64 = db
        .query_one(st("SELECT (SELECT count(*) FROM idm_actions WHERE case_person_id = $1) + (SELECT count(*) FROM idm_statements WHERE case_person_id = $1) AS n", vec![id.into()]))
        .await?
        .ok_or_else(unreadable)?
        .try_get("", "n")?;
    if decided || used > 0 {
        return Err(AppError::Conflict("This person has a finding, an action or a statement on the case, so they can't be removed.".into()));
    }
    db.execute(st("UPDATE idm_case_people SET removed_at = now(), removed_by = $2, removed_reason_sealed = $3 WHERE id = $1", vec![id.into(), me.0.id.into(), sealed(&reason)?])).await?;
    audit(db, me, Entry { case: Some(p.case), entity: "person", id: Some(id), action: "removed", summary: "Removed a person from the case".into(), reason: &reason }).await?;
    load_detail(db, p.case, reply(me)).await
}

// ---- findings and actions ----

/// `POST /infractions/case-people/{id}/finding` (DecideFindings): this respondent's finding, and no one else's.
pub async fn decide_finding(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, f: &FindingInput) -> AppResult<CaseDetail> {
    me.require(Permission::DecideFindings)?;
    let p = tagged(db, id).await?;
    if p.role != PersonRole::Respondent {
        return Err(AppError::bad("Only a respondent has a finding."));
    }
    need_open(&p.status, p.archived)?;
    if p.finding != f.expected {
        return Err(AppError::Conflict("This finding was changed by someone else. Reload and try again.".into()));
    }
    let current = p.finding.unwrap_or(FindingStatus::Pending);
    let needs = current.change(f.status).map_err(|m| AppError::Conflict(m.into()))?;
    let reason = if needs { required(&f.reason, MAX_REASON, "reason")? } else { clean(&f.reason, MAX_REASON, "reason")? };
    db.execute(st("INSERT INTO idm_findings (case_person_id, status, reason_sealed, decided_by) VALUES ($1, $2, $3, $4)", vec![id.into(), f.status.as_str().into(), sealed(&reason)?, me.0.id.into()])).await?;
    db.execute(st("UPDATE idm_case_people SET finding_status = $2, finding_at = now() WHERE id = $1", vec![id.into(), f.status.as_str().into()])).await?;
    audit(db, me, Entry { case: Some(p.case), entity: "finding", id: Some(id), action: "finding", summary: format!("{} \u{2192} {}", current.label(), f.status.label()), reason: &reason }).await?;
    refresh_marks(db, p.worker).await?;
    load_detail(db, p.case, reply(me)).await
}

/// `POST /infractions/case-people/{id}/actions` (Record): a proposal for a respondent whose finding is Confirmed. Nothing is applied.
pub async fn propose_action(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, a: &ActionInput) -> AppResult<CaseDetail> {
    me.require(Permission::RecordInfractions)?;
    let p = tagged(db, id).await?;
    if p.role != PersonRole::Respondent {
        return Err(AppError::bad("Only a respondent can have a disciplinary action."));
    }
    need_open(&p.status, p.archived)?;
    if p.finding != Some(FindingStatus::Confirmed) {
        return Err(AppError::Conflict("An action can be proposed only after the finding is confirmed.".into()));
    }
    let reason = required(&a.reason, MAX_REASON, "reason")?;
    if let (Some(from), Some(to)) = (a.effective_from, a.effective_to) {
        if to < from {
            return Err(AppError::bad("The end date can't be before the start date."));
        }
    }
    let t = db.query_one(st("SELECT name, active FROM idm_action_types WHERE id = $1", vec![a.action_type_id.into()])).await?.ok_or_else(|| AppError::not_found("action type"))?;
    if !t.try_get::<bool>("", "active")? {
        return Err(AppError::bad("That action type is retired. Choose an active one."));
    }
    let action: Uuid = db
        .query_one(st(
            "INSERT INTO idm_actions (case_person_id, action_type_id, status, reason_sealed, effective_from, effective_to, proposed_by) VALUES ($1, $2, 'Proposed', $3, $4, $5, $6) RETURNING id",
            vec![id.into(), a.action_type_id.into(), sealed(&reason)?, a.effective_from.into(), a.effective_to.into(), me.0.id.into()],
        ))
        .await?
        .ok_or_else(unreadable)?
        .try_get("", "id")?;
    audit(db, me, Entry { case: Some(p.case), entity: "action", id: Some(action), action: "action proposed", summary: format!("Proposed {}", t.try_get::<String>("", "name")?), reason: &reason }).await?;
    load_detail(db, p.case, reply(me)).await
}

/// `POST /infractions/actions/{id}/step` (ApproveDiscipline to approve or reject, never one's own proposal; Record for the rest).
pub async fn step_action(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, s: &ActionStep) -> AppResult<CaseDetail> {
    me.require(if ActionStatus::is_decision(s.to) { Permission::ApproveDiscipline } else { Permission::RecordInfractions })?;
    let r = db
        .query_one(st(
            "SELECT a.status, a.version, a.proposed_by, p.finding_status, c.id AS case_id, c.status AS case_status, c.archived, t.name AS action_type \
             FROM idm_actions a JOIN idm_case_people p ON p.id = a.case_person_id JOIN idm_cases c ON c.id = p.case_id JOIN idm_action_types t ON t.id = a.action_type_id \
             WHERE a.id = $1 FOR UPDATE OF a, c",
            vec![id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("action"))?;
    let (case, from): (Uuid, ActionStatus) = (r.try_get("", "case_id")?, parsed(&r, "status", ActionStatus::parse)?);
    need_open(&parsed(&r, "case_status", CaseStatus::parse)?, r.try_get("", "archived")?)?;
    stale(s.version, r.try_get("", "version")?)?;
    if !from.next().contains(&s.to) {
        return Err(AppError::Conflict(format!("An action that is {} can't move to {}.", from.label().to_lowercase(), s.to.label().to_lowercase())));
    }
    if ActionStatus::is_decision(s.to) && r.try_get::<Uuid>("", "proposed_by")? == me.0.id {
        return Err(AppError::forbidden("You proposed this action, so someone else has to approve or reject it."));
    }
    if s.to == ActionStatus::Approved && parsed_opt(&r, "finding_status", FindingStatus::parse)? != Some(FindingStatus::Confirmed) {
        return Err(AppError::Conflict("The finding is no longer confirmed, so the action can't be approved.".into()));
    }
    let reason = if ActionStatus::needs_reason(s.to) { required(&s.reason, MAX_REASON, "reason")? } else { clean(&s.reason, MAX_REASON, "reason")? };
    db.execute(st(
        "UPDATE idm_actions SET status = $2, step_reason_sealed = $3, version = version + 1, \
         decided_by = CASE WHEN $4 THEN $5 ELSE decided_by END, decided_at = CASE WHEN $4 THEN now() ELSE decided_at END, \
         implemented_at = CASE WHEN $2 = 'Implemented' THEN now() ELSE implemented_at END, completed_at = CASE WHEN $2 = 'Completed' THEN now() ELSE completed_at END WHERE id = $1",
        vec![id.into(), s.to.as_str().into(), sealed(&reason)?, ActionStatus::is_decision(s.to).into(), me.0.id.into()],
    ))
    .await?;
    audit(db, me, Entry { case: Some(case), entity: "action", id: Some(id), action: "action moved", summary: format!("{}: {} \u{2192} {}", r.try_get::<String>("", "action_type")?, from.label(), s.to.label()), reason: &reason }).await?;
    load_detail(db, case, reply(me)).await
}
