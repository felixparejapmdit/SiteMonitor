//! The one write path for Financial projects and BOQ items (Phase 14A; BMP-928-H01, D-77 to D-79).
//!
//! Each function runs in the caller's transaction, checks its permission first, validates with
//! `shared`, locks the project row, checks the version, writes, and appends exactly one audit row.
//! Nothing here commits: the route commits and then tells the live hub.

use std::collections::HashMap;

use anyhow::anyhow;
use chrono::{DateTime, NaiveDate, Utc};
use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
use serde_json::{json, Value};
use uuid::Uuid;

use shared::financial::{self, Amount, BoqInput, BoqRow, BoqUpdate, DeleteRequest, MoveRequest, ProjectInput, ProjectRow, ProjectUpdate, ValidBoq};
use shared::money::{boq_status, Cents, Qty, Stage};
use shared::Permission;

use crate::error::{AppError, AppResult};
use crate::services::financial_links as links;
use crate::services::vault;
use crate::state::CurrentUser;

pub const MAX_REASON: usize = 1000;

/// The one order of a project's BOQ items. The list, the renumbering and the totals all use it.
pub const BOQ_ORDER: &str = "ORDER BY sort_order NULLS LAST, source_created_at NULLS LAST, created_at, id";

/// Open review items about a project's records (a record quarantined before it had a project
/// shows in the review list only).
pub const OPEN_REVIEWS_OF_PROJECT: &str = "(SELECT count(*) FROM bmp_review_items r WHERE r.status = 'Open' AND ( \
    (r.collection = 'projects' AND r.source_key = p.source_id) \
    OR (r.collection = 'boq_items' AND r.source_key IN (SELECT source_id FROM bmp_boq_items WHERE project_id = p.id)) \
    OR (r.collection = 'purchases' AND r.source_key IN (SELECT source_id FROM bmp_purchases WHERE project_id = p.id)) \
    OR (r.collection = 'incomes' AND r.source_key IN (SELECT source_id FROM bmp_incomes WHERE project_id = p.id)) \
    OR (r.collection = 'audit_logs' AND r.source_key IN (SELECT source_id FROM bmp_audit_events WHERE project_id = p.id))))";

const STALE: &str = "Somebody changed this first. Reload and try again.";

pub(crate) fn stmt(sql: &str, values: Vec<sea_orm::Value>) -> Statement {
    Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, values)
}

pub(crate) fn stale(version: i32, current: i32) -> AppResult<()> {
    if version == current {
        Ok(())
    } else {
        Err(AppError::Conflict(STALE.into()))
    }
}

pub(crate) fn plain(v: Option<Value>) -> AppResult<String> {
    Ok(match v {
        Some(v) => vault::open(v)?.as_str().unwrap_or_default().to_string(),
        None => String::new(),
    })
}

pub(crate) fn sealed_text(text: &str) -> AppResult<Option<Value>> {
    if text.is_empty() {
        Ok(None)
    } else {
        Ok(Some(vault::seal(&Value::String(text.to_string()))?))
    }
}

/// A deletion's reason, checked and sealed (the audit row keeps it sealed).
pub(crate) fn reason(text: &str) -> AppResult<Value> {
    let r = text.trim();
    if r.is_empty() {
        return Err(AppError::bad("Say why this is being deleted."));
    }
    if r.chars().count() > MAX_REASON {
        return Err(AppError::bad(format!("Keep the reason under {MAX_REASON} characters.")));
    }
    vault::seal(&Value::String(r.to_string()))
}

pub(crate) fn words(n: i64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

pub(crate) async fn count(db: &impl ConnectionTrait, sql: &str, id: Uuid) -> AppResult<i64> {
    Ok(db.query_one(stmt(sql, vec![id.into()])).await?.map(|r| r.try_get::<i64>("", "n")).transpose()?.unwrap_or(0))
}

pub(crate) async fn returning_id(db: &impl ConnectionTrait, sql: &str, values: Vec<sea_orm::Value>) -> AppResult<Uuid> {
    let row = db.query_one(stmt(sql, values)).await?.ok_or_else(|| AppError::Internal(anyhow!("an insert returned no row")))?;
    Ok(row.try_get("", "id")?)
}

// ---- state, locks and the audit trail ----

/// A project's stored fields as the audit trail, the version check and the restore see them.
pub(crate) struct ProjectState {
    pub(crate) origin: String,
    pub(crate) version: i32,
    pub(crate) name: String,
    pub(crate) client: String,
    pub(crate) scope: String,
    pub(crate) start_date: Option<NaiveDate>,
    pub(crate) status: Option<String>,
    pub(crate) created_at: DateTime<Utc>,
    pub(crate) created_by: Option<Uuid>,
    pub(crate) audited_at: Option<DateTime<Utc>>,
    pub(crate) closed_at: Option<DateTime<Utc>>,
    pub(crate) auditor: String,
    pub(crate) return_ref: String,
    pub(crate) closeout_notes: String,
    pub(crate) returned_cents: Option<i64>,
}

impl ProjectState {
    pub(crate) fn snapshot(&self) -> Value {
        json!({
            "origin": self.origin, "version": self.version, "name": self.name, "client": self.client, "scope": self.scope, "start_date": self.start_date,
            "status": self.status, "created_at": self.created_at, "created_by": self.created_by, "audited_at": self.audited_at, "closed_at": self.closed_at,
            "auditor": self.auditor, "return_ref": self.return_ref, "closeout_notes": self.closeout_notes, "returned_cents": self.returned_cents
        })
    }
}

/// Reads a project and takes its row lock (`FOR UPDATE`): every write to the project or its BOQ
/// starts here, so two writers queue instead of racing.
pub(crate) async fn project_state(db: &impl ConnectionTrait, id: Uuid) -> AppResult<ProjectState> {
    let r = db
        .query_one(stmt(
            "SELECT origin, version, name, client_sealed, scope, start_date, status, created_at, created_by, audited_at, closed_at, audited_by_sealed, return_ref_sealed, \
             closeout_notes_sealed, returned_cents FROM bmp_projects WHERE id = $1 FOR UPDATE",
            vec![id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("project"))?;
    Ok(ProjectState {
        origin: r.try_get("", "origin")?,
        version: r.try_get("", "version")?,
        name: r.try_get("", "name")?,
        client: plain(r.try_get("", "client_sealed")?)?,
        scope: r.try_get::<Option<String>>("", "scope")?.unwrap_or_default(),
        start_date: r.try_get("", "start_date")?,
        status: r.try_get("", "status")?,
        created_at: r.try_get("", "created_at")?,
        created_by: r.try_get("", "created_by")?,
        audited_at: r.try_get("", "audited_at")?,
        closed_at: r.try_get("", "closed_at")?,
        auditor: plain(r.try_get("", "audited_by_sealed")?)?,
        return_ref: plain(r.try_get("", "return_ref_sealed")?)?,
        closeout_notes: plain(r.try_get("", "closeout_notes_sealed")?)?,
        returned_cents: r.try_get("", "returned_cents")?,
    })
}

/// A BOQ item's stored fields. `project` is the project it belongs to.
pub(crate) struct ItemState {
    project: Uuid,
    version: i32,
    origin: String,
    name: String,
    category: Option<String>,
    quantity: Option<i64>,
    unit: Option<String>,
    unit_price: Option<i64>,
    total: Option<i64>,
    sort_order: Option<i32>,
    created_at: DateTime<Utc>,
    created_by: Option<Uuid>,
}

impl ItemState {
    pub(crate) fn snapshot(&self) -> Value {
        json!({ "version": self.version, "origin": self.origin, "project_id": self.project, "name": self.name, "category": self.category, "quantity_e4": self.quantity,
            "unit": self.unit, "unit_price_cents": self.unit_price, "total_cents": self.total, "sort_order": self.sort_order,
            "created_at": self.created_at, "created_by": self.created_by })
    }
}

/// Locks the item's project first, then reads the item under its own lock: the order every BOQ write uses.
pub(crate) async fn item_state(db: &impl ConnectionTrait, id: Uuid) -> AppResult<ItemState> {
    let project = project_of(db, id).await?;
    project_state(db, project).await?;
    let r = db
        .query_one(stmt(
            "SELECT version, origin, item_name, category, quantity_e4, unit, est_unit_cents, est_total_cents, sort_order, created_at, created_by FROM bmp_boq_items WHERE id = $1 FOR UPDATE",
            vec![id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("BOQ item"))?;
    Ok(ItemState {
        project,
        version: r.try_get("", "version")?,
        origin: r.try_get("", "origin")?,
        name: r.try_get("", "item_name")?,
        category: r.try_get("", "category")?,
        quantity: r.try_get("", "quantity_e4")?,
        unit: r.try_get("", "unit")?,
        unit_price: r.try_get("", "est_unit_cents")?,
        total: r.try_get("", "est_total_cents")?,
        sort_order: r.try_get("", "sort_order")?,
        created_at: r.try_get("", "created_at")?,
        created_by: r.try_get("", "created_by")?,
    })
}

pub async fn project_of(db: &impl ConnectionTrait, id: Uuid) -> AppResult<Uuid> {
    let r = db.query_one(stmt("SELECT project_id FROM bmp_boq_items WHERE id = $1", vec![id.into()])).await?.ok_or_else(|| AppError::not_found("BOQ item"))?;
    Ok(r.try_get("", "project_id")?)
}

/// One audit row for one request: the record before and after, sealed, and the reason when given.
pub(crate) struct Entry {
    pub(crate) entity: &'static str,
    pub(crate) id: Uuid,
    pub(crate) project: Uuid,
    pub(crate) action: &'static str,
    pub(crate) before: Option<Value>,
    pub(crate) after: Option<Value>,
    pub(crate) reason: Option<Value>,
}

pub(crate) async fn audit(db: &impl ConnectionTrait, me: &CurrentUser, e: Entry) -> AppResult<()> {
    let seal = |v: Option<Value>| -> AppResult<Option<Value>> { v.map(|v| vault::seal(&v)).transpose() };
    db.execute(stmt(
        "INSERT INTO bmp_audit_events (origin, actor, entity_type, entity_id, project_id, action, before_sealed, after_sealed, reason_sealed) \
         VALUES ('native', $1, $2, $3, $4, $5, $6, $7, $8)",
        vec![me.0.id.into(), e.entity.into(), e.id.into(), e.project.into(), e.action.into(), seal(e.before)?.into(), seal(e.after)?.into(), e.reason.into()],
    ))
    .await?;
    Ok(())
}

// ---- reads shared by the routes and the writes ----

/// Projects matching `filter` (SQL over the alias `p`), in the list's order.
pub async fn project_rows(db: &impl ConnectionTrait, filter: &str, values: Vec<sea_orm::Value>) -> AppResult<Vec<ProjectRow>> {
    let rows = db
        .query_all(stmt(
            &format!(
                "SELECT p.id, p.source_id, p.origin, p.version, p.name, p.client_sealed, p.scope, p.status, p.start_date, p.audited_at, p.closed_at, p.audited_by_sealed, p.return_ref_sealed, p.closeout_notes_sealed, p.returned_cents, \
                 (SELECT count(*) FROM bmp_purchases WHERE project_id = p.id) AS purchases, \
                 (SELECT count(*) FROM bmp_boq_items WHERE project_id = p.id) AS boq_items, \
                 (SELECT count(*) FROM bmp_incomes WHERE project_id = p.id) AS incomes, \
                 {OPEN_REVIEWS_OF_PROJECT} AS open_reviews \
                 FROM bmp_projects p WHERE {filter} ORDER BY p.source_created_at NULLS LAST, p.created_at, p.id"
            ),
            values,
        ))
        .await?;
    rows.iter()
        .map(|r| {
            Ok(ProjectRow {
                id: r.try_get("", "id")?,
                source_id: r.try_get("", "source_id")?,
                origin: r.try_get("", "origin")?,
                version: r.try_get("", "version")?,
                name: r.try_get("", "name")?,
                client: plain(r.try_get("", "client_sealed")?)?,
                scope: r.try_get::<Option<String>>("", "scope")?.unwrap_or_default(),
                status: r.try_get("", "status")?,
                start_date: r.try_get("", "start_date")?,
                purchases: r.try_get("", "purchases")?,
                boq_items: r.try_get("", "boq_items")?,
                incomes: r.try_get("", "incomes")?,
                open_review_items: r.try_get("", "open_reviews")?,
                audited_at: r.try_get("", "audited_at")?,
                closed_at: r.try_get("", "closed_at")?,
                returned: amount_of(r, "returned_cents")?,
                return_ref: plain(r.try_get("", "return_ref_sealed")?)?,
                auditor: plain(r.try_get("", "audited_by_sealed")?)?,
                closeout_notes: plain(r.try_get("", "closeout_notes_sealed")?)?,
                surplus: Cents::ZERO,
            })
        })
        .collect()
}

/// One project, as the list shows it. The client is sealed at rest (O-08) and readable by anyone who
/// sees Financial records (D-76), as in the list.
pub async fn detail(db: &impl ConnectionTrait, id: Uuid) -> AppResult<ProjectRow> {
    let mut row = project_rows(db, "p.id = $1", vec![id.into()]).await?.pop().ok_or_else(|| AppError::not_found("project"))?;
    row.surplus = crate::services::financial_closeout::surplus(db, id).await?;
    Ok(row)
}

pub async fn project_exists(db: &impl ConnectionTrait, id: Uuid) -> AppResult<()> {
    match db.query_one(stmt("SELECT 1 AS found FROM bmp_projects WHERE id = $1", vec![id.into()])).await? {
        Some(_) => Ok(()),
        None => Err(AppError::not_found("project")),
    }
}

/// Each BOQ item's linked purchases' stages (an unreadable stage is `None`), by item.
pub async fn links_of(db: &impl ConnectionTrait, project: Uuid) -> AppResult<HashMap<Uuid, Vec<Option<Stage>>>> {
    let mut map: HashMap<Uuid, Vec<Option<Stage>>> = HashMap::new();
    for r in db
        .query_all(stmt(
            "SELECT pb.boq_item_id, p.stage FROM bmp_purchase_boq pb JOIN bmp_purchases p ON p.id = pb.purchase_id WHERE pb.project_id = $1",
            vec![project.into()],
        ))
        .await?
    {
        let stage: Option<String> = r.try_get("", "stage")?;
        map.entry(r.try_get("", "boq_item_id")?).or_default().push(stage.as_deref().and_then(Stage::parse));
    }
    Ok(map)
}

pub(crate) fn amount_of(r: &sea_orm::QueryResult, col: &str) -> AppResult<Option<Amount>> {
    Ok(r.try_get::<Option<i64>>("", col)?.map(|c| Amount::from(Cents(c))))
}

/// A project's BOQ in order, with each item's status (BMP 1130-1169).
pub async fn boq_rows(db: &impl ConnectionTrait, project: Uuid) -> AppResult<Vec<BoqRow>> {
    let links = links_of(db, project).await?;
    let rows = db
        .query_all(stmt(
            &format!("SELECT id, version, origin, item_name, category, quantity_e4, unit, est_unit_cents, est_total_cents, sort_order FROM bmp_boq_items WHERE project_id = $1 {BOQ_ORDER}"),
            vec![project.into()],
        ))
        .await?;
    rows.iter()
        .map(|r| {
            let id: Uuid = r.try_get("", "id")?;
            let no_links: &[Option<Stage>] = &[];
            Ok(BoqRow {
                id,
                version: r.try_get("", "version")?,
                origin: r.try_get("", "origin")?,
                name: r.try_get("", "item_name")?,
                category: r.try_get("", "category")?,
                quantity: r.try_get::<Option<i64>>("", "quantity_e4")?.map(|q| Qty(q).format()),
                unit: r.try_get("", "unit")?,
                unit_price: amount_of(r, "est_unit_cents")?,
                total: amount_of(r, "est_total_cents")?,
                status: boq_status(links.get(&id).map_or(no_links, Vec::as_slice)),
                sort_order: r.try_get("", "sort_order")?,
            })
        })
        .collect()
}

pub async fn boq_row(db: &impl ConnectionTrait, id: Uuid) -> AppResult<BoqRow> {
    let project = project_of(db, id).await?;
    boq_rows(db, project).await?.into_iter().find(|r| r.id == id).ok_or_else(|| AppError::not_found("BOQ item"))
}

/// Item ids in the BOQ order.
pub(crate) async fn order_of(db: &impl ConnectionTrait, project: Uuid) -> AppResult<Vec<Uuid>> {
    db.query_all(stmt(&format!("SELECT id FROM bmp_boq_items WHERE project_id = $1 {BOQ_ORDER}"), vec![project.into()]))
        .await?
        .iter()
        .map(|r| Ok(r.try_get("", "id")?))
        .collect()
}

/// Sets `sort_order` to 1..n in the given order. Only rows whose number changes are written, and no
/// version moves: one person's move never makes another's open edit stale.
pub(crate) async fn write_order(db: &impl ConnectionTrait, ids: &[Uuid]) -> AppResult<()> {
    for (i, id) in ids.iter().enumerate() {
        db.execute(stmt("UPDATE bmp_boq_items SET sort_order = $2 WHERE id = $1 AND sort_order IS DISTINCT FROM $2", vec![(*id).into(), ((i + 1) as i32).into()]))
            .await?;
    }
    Ok(())
}

// ---- projects ----

/// Creates a native project, `active` (D-79), and returns its id.
pub async fn create_project(db: &impl ConnectionTrait, me: &CurrentUser, input: &ProjectInput) -> AppResult<Uuid> {
    me.require(Permission::EditFinancial)?;
    let v = financial::validate_project(input).map_err(|e| AppError::bad(financial::field_words(&e)))?;
    let id = returning_id(
        db,
        "INSERT INTO bmp_projects (origin, name, client_sealed, scope, start_date, status, created_by) VALUES ('native', $1, $2, $3, $4, 'active', $5) RETURNING id",
        vec![v.name.clone().into(), sealed_text(&v.client)?.into(), v.scope.clone().into(), v.start_date.into(), me.0.id.into()],
    )
    .await?;
    let after = project_state(db, id).await?;
    audit(db, me, Entry { entity: "project", id, project: id, action: "CREATE", before: None, after: Some(after.snapshot()), reason: None }).await?;
    Ok(id)
}

/// Edits a project's name, client, scope and start date (D-79). Imported projects can be edited too.
pub async fn edit_project(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, u: &ProjectUpdate) -> AppResult<()> {
    me.require(Permission::EditFinancial)?;
    let v = financial::validate_project(&u.project).map_err(|e| AppError::bad(financial::field_words(&e)))?;
    let before = project_state(db, id).await?;
    stale(u.version, before.version)?;
    db.execute(stmt(
        "UPDATE bmp_projects SET name = $2, client_sealed = $3, scope = $4, start_date = $5, version = version + 1, updated_at = now() WHERE id = $1",
        vec![id.into(), v.name.clone().into(), sealed_text(&v.client)?.into(), v.scope.clone().into(), v.start_date.into()],
    ))
    .await?;
    let before_snap = before.snapshot();
    let after = project_state(db, id).await?;
    audit(db, me, Entry { entity: "project", id, project: id, action: "UPDATE", before: Some(before_snap), after: Some(after.snapshot()), reason: None }).await
}

/// Deletes a native project with nothing under it (D-77). Imported projects are never deleted.
pub async fn delete_project(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, req: &DeleteRequest) -> AppResult<()> {
    me.require(Permission::ApproveFinancial)?;
    let why = reason(&req.reason)?;
    let p = project_state(db, id).await?;
    stale(req.version, p.version)?;
    if p.origin != "native" {
        return Err(AppError::Conflict("This project was imported from a BMP backup, so it can't be deleted.".into()));
    }
    if links::work_of(db, id).await? > 0 {
        return Err(AppError::Conflict(links::PROJECT_LINKED.into()));
    }
    // Every table that references a project (migration 33), so a refusal is a 409 in words, never a foreign-key 500.
    // bmp_purchase_boq rows always come with a purchase, so the purchases count covers them.
    for (table, one, many) in [
        ("bmp_boq_items", "BOQ item", "BOQ items"),
        ("bmp_purchases", "purchase", "purchases"),
        ("bmp_batches", "purchase batch", "purchase batches"),
        ("bmp_charges", "charge", "charges"),
        ("bmp_incomes", "income", "incomes"),
        ("bmp_attachments", "attachment", "attachments"),
    ] {
        let n = count(db, &format!("SELECT count(*) AS n FROM {table} WHERE project_id = $1"), id).await?;
        if n > 0 {
            return Err(AppError::Conflict(format!("This project can't be deleted: it has {}.", words(n, one, many))));
        }
    }
    let before = p.snapshot();
    // A link made between the check and the delete is the same refusal, never a 500.
    db.execute(stmt("DELETE FROM bmp_projects WHERE id = $1", vec![id.into()])).await.map_err(|e| links::if_linked(e, links::PROJECT_LINKED))?;
    audit(db, me, Entry { entity: "project", id, project: id, action: "DELETE", before: Some(before), after: None, reason: Some(why) }).await
}

// ---- BOQ items ----

/// Adds a validated item at place `at` (0-based; past the end means the end) and renumbers the list.
async fn add_item(db: &impl ConnectionTrait, me: &CurrentUser, project: Uuid, at: Option<usize>, v: &ValidBoq) -> AppResult<Uuid> {
    project_state(db, project).await?;
    let mut ids = order_of(db, project).await?;
    let id = Uuid::new_v4();
    db.execute(stmt(
        "INSERT INTO bmp_boq_items (id, origin, project_id, item_name, category, quantity_e4, unit, est_unit_cents, est_total_cents, created_by) \
         VALUES ($1, 'native', $2, $3, $4, $5, $6, $7, $8, $9)",
        vec![
            id.into(),
            project.into(),
            v.name.clone().into(),
            v.category.clone().into(),
            v.quantity.0.into(),
            v.unit.clone().into(),
            v.unit_price.0.into(),
            v.total.0.into(),
            me.0.id.into(),
        ],
    ))
    .await?;
    ids.insert(at.unwrap_or(ids.len()).min(ids.len()), id);
    write_order(db, &ids).await?;
    let after = item_state(db, id).await?;
    audit(db, me, Entry { entity: "boq", id, project, action: "CREATE", before: None, after: Some(after.snapshot()), reason: None }).await?;
    Ok(id)
}

/// Inserts a BOQ item at `at` (default the end).
pub async fn insert_boq(db: &impl ConnectionTrait, me: &CurrentUser, project: Uuid, at: Option<usize>, input: &BoqInput) -> AppResult<Uuid> {
    me.require(Permission::EditFinancial)?;
    let v = financial::validate_boq(input).map_err(|e| AppError::bad(financial::field_words(&e)))?;
    add_item(db, me, project, at, &v).await
}

/// Edits an item. An imported item keeps its origin and source id, so a re-import still finds it
/// and leaves the edit alone; its first edit must meet the rule (D-78).
pub async fn edit_boq(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, u: &BoqUpdate) -> AppResult<()> {
    me.require(Permission::EditFinancial)?;
    let v = financial::validate_boq(&u.item).map_err(|e| AppError::bad(financial::field_words(&e)))?;
    let before = item_state(db, id).await?;
    stale(u.version, before.version)?;
    db.execute(stmt(
        "UPDATE bmp_boq_items SET item_name = $2, category = $3, quantity_e4 = $4, unit = $5, est_unit_cents = $6, est_total_cents = $7, \
         version = version + 1, updated_at = now() WHERE id = $1",
        vec![id.into(), v.name.into(), v.category.into(), v.quantity.0.into(), v.unit.into(), v.unit_price.0.into(), v.total.0.into()],
    ))
    .await?;
    let after = item_state(db, id).await?;
    audit(db, me, Entry { entity: "boq", id, project: before.project, action: "UPDATE", before: Some(before.snapshot()), after: Some(after.snapshot()), reason: None }).await
}

/// Moves an item to a 0-based place (past the end means the end). A move that changes nothing is a no-op.
pub async fn move_boq(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, req: &MoveRequest) -> AppResult<()> {
    me.require(Permission::EditFinancial)?;
    let before = item_state(db, id).await?;
    stale(req.version, before.version)?;
    let mut ids = order_of(db, before.project).await?;
    let from = ids.iter().position(|x| *x == id).ok_or_else(|| AppError::not_found("BOQ item"))?;
    let to = req.to.min(ids.len() - 1);
    if to == from {
        return Ok(());
    }
    ids.remove(from);
    ids.insert(to, id);
    write_order(db, &ids).await?;
    db.execute(stmt("UPDATE bmp_boq_items SET version = version + 1, updated_at = now() WHERE id = $1", vec![id.into()])).await?;
    let after = item_state(db, id).await?;
    audit(db, me, Entry { entity: "boq", id, project: before.project, action: "UPDATE", before: Some(before.snapshot()), after: Some(after.snapshot()), reason: None })
        .await
}

/// Copies an item right after itself, named "<name> (copy)". The copy goes through the same rule.
pub async fn duplicate_boq(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid) -> AppResult<Uuid> {
    me.require(Permission::EditFinancial)?;
    let src = item_state(db, id).await?;
    let (Some(quantity), Some(unit_price)) = (src.quantity, src.unit_price) else {
        return Err(AppError::bad("Complete this item's quantity and price before you copy it."));
    };
    let input = BoqInput {
        item_name: format!("{} (copy)", src.name),
        category: src.category.clone(),
        quantity: Qty(quantity).format(),
        unit: src.unit.clone(),
        unit_price: Cents(unit_price).format(),
    };
    let v = financial::validate_boq(&input).map_err(|e| AppError::bad(financial::field_words(&e)))?;
    let ids = order_of(db, src.project).await?;
    let at = ids.iter().position(|x| *x == id).map(|i| i + 1);
    add_item(db, me, src.project, at, &v).await
}

/// Deletes a native item that no purchase links to (D-77).
pub async fn delete_boq(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, req: &DeleteRequest) -> AppResult<()> {
    me.require(Permission::ApproveFinancial)?;
    let why = reason(&req.reason)?;
    let before = item_state(db, id).await?;
    stale(req.version, before.version)?;
    if before.origin != "native" {
        return Err(AppError::Conflict("This item was imported from a BMP backup, so it can't be deleted.".into()));
    }
    let links = count(db, "SELECT count(*) AS n FROM bmp_purchase_boq WHERE boq_item_id = $1", id).await?;
    if links > 0 {
        let who = if links == 1 { "1 purchase links".to_string() } else { format!("{links} purchases link") };
        return Err(AppError::Conflict(format!("{who} to it, so it can't be deleted.")));
    }
    db.execute(stmt("DELETE FROM bmp_boq_items WHERE id = $1", vec![id.into()])).await?;
    let ids = order_of(db, before.project).await?;
    write_order(db, &ids).await?;
    audit(db, me, Entry { entity: "boq", id, project: before.project, action: "DELETE", before: Some(before.snapshot()), after: None, reason: Some(why) }).await
}

/// Distinct item names for the suggestions (BMP-232-11), at most 500, sorted.
pub async fn boq_names(db: &impl ConnectionTrait) -> AppResult<Vec<String>> {
    db.query_all(stmt("SELECT DISTINCT item_name FROM bmp_boq_items ORDER BY item_name LIMIT 500", vec![]))
        .await?
        .iter()
        .map(|r| Ok(r.try_get("", "item_name")?))
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use sea_orm::{DatabaseConnection, DatabaseTransaction, TransactionTrait};
    use shared::money::BoqStatus;
    use shared::{AccessOverrides, User, UserRole};

    const FIXTURE: &str = include_str!("../../tests/fixtures/bmp_v33_synthetic.json");

    pub(crate) fn who(role: UserRole, granted: &[Permission], actor: Uuid) -> CurrentUser {
        let mut u: User = serde_json::from_value(json!({ "id": actor, "name": "", "role": role, "phone": "", "username": "", "assigned_area_ids": [] })).unwrap();
        // The Financial workspace comes with every grant here: without it `effective` drops every Financial permission (D-76).
        let granted = [&[Permission::AccessFinancial][..], granted].concat();
        u.permissions = AccessOverrides { granted, revoked: vec![] }.effective(role);
        CurrentUser(u)
    }

    /// A transaction with the BMP tables emptied, and a real account to act as (`created_by` is a foreign key).
    pub(crate) async fn start(db: &DatabaseConnection) -> (DatabaseTransaction, Option<Uuid>) {
        let txn = db.begin().await.unwrap();
        let tables: Vec<&str> = crate::tables::ALL.iter().map(|(t, _)| *t).filter(|t| t.starts_with("bmp_") || t.starts_with("fin_")).collect();
        crate::testdb::estate_lock(&txn).await;
        txn.execute_unprepared(&format!("TRUNCATE {}", tables.join(", "))).await.unwrap();
        let actor = txn.query_one(stmt("SELECT id FROM users LIMIT 1", vec![])).await.unwrap().map(|r| r.try_get("", "id").unwrap());
        (txn, actor)
    }

    /// Native audit rows, optionally of one action.
    pub(crate) async fn audits(db: &impl ConnectionTrait, action: &str) -> i64 {
        db.query_one(stmt("SELECT count(*) AS n FROM bmp_audit_events WHERE origin = 'native' AND action = $1", vec![action.into()])).await.unwrap().unwrap().try_get("", "n").unwrap()
    }

    pub(crate) fn project(name: &str) -> ProjectInput {
        ProjectInput { name: name.into(), client: Some("Acme".into()), scope: None, start_date: None }
    }

    pub(crate) fn item(name: &str, qty: &str, price: &str) -> BoqInput {
        BoqInput { item_name: name.into(), category: None, quantity: qty.into(), unit: None, unit_price: price.into() }
    }

    fn names(rows: &[BoqRow]) -> Vec<&str> {
        rows.iter().map(|r| r.name.as_str()).collect()
    }

    #[tokio::test]
    async fn the_project_lifecycle_writes_once_per_request_and_refuses_what_has_history() {
        let Some(db) = crate::testdb::connect().await else { return };
        let (txn, Some(actor)) = start(&db).await else { return };
        let editor = who(UserRole::OfficeAdmin, &[Permission::ViewFinancial, Permission::EditFinancial], actor);
        let approver = who(UserRole::OfficeAdmin, &[Permission::ViewFinancial, Permission::EditFinancial, Permission::ApproveFinancial], actor);
        let viewer = who(UserRole::OfficeAdmin, &[Permission::ViewFinancial], actor);

        assert!(matches!(create_project(&txn, &viewer, &project("X")).await, Err(AppError::Forbidden(_))), "viewing is not writing");
        let id = create_project(&txn, &editor, &project("  Tower A  ")).await.unwrap();
        assert_eq!(audits(&txn, "CREATE").await, 1);
        let created = detail(&txn, id).await.unwrap();
        assert_eq!((created.name.as_str(), created.status.as_deref(), created.version, created.client.as_str()), ("Tower A", Some("active"), 1, "Acme"));
        let sealed: Value = txn.query_one(stmt("SELECT client_sealed FROM bmp_projects WHERE id = $1", vec![id.into()])).await.unwrap().unwrap().try_get("", "client_sealed").unwrap();
        assert!(!sealed.to_string().contains("Acme"), "the client is sealed at rest (O-08)");

        let edit = |version: i32, name: &str| ProjectUpdate { version, project: ProjectInput { name: name.into(), ..project("") } };
        assert!(matches!(edit_project(&txn, &editor, id, &edit(1, "")).await, Err(AppError::BadRequest(_))), "a blank name is refused");
        assert!(matches!(edit_project(&txn, &editor, id, &edit(9, "Stale")).await, Err(AppError::Conflict(_))), "a stale version is a 409");
        edit_project(&txn, &editor, id, &edit(1, "Tower B")).await.unwrap();
        assert_eq!((audits(&txn, "UPDATE").await, detail(&txn, id).await.unwrap().version), (1, 2));

        let delete = |version: i32| DeleteRequest { reason: "Entered twice".into(), version };
        assert!(matches!(delete_project(&txn, &editor, id, &delete(2)).await, Err(AppError::Forbidden(_))), "a delete needs Approve");
        assert!(matches!(delete_project(&txn, &approver, id, &DeleteRequest { reason: " ".into(), version: 2 }).await, Err(AppError::BadRequest(_))));
        insert_boq(&txn, &editor, id, None, &item("Cement", "1", "1")).await.unwrap();
        assert!(matches!(delete_project(&txn, &approver, id, &delete(2)).await, Err(AppError::Conflict(m)) if m.contains("1 BOQ item")), "a project with items is refused, in words");
        let other = create_project(&txn, &editor, &project("Empty")).await.unwrap();
        delete_project(&txn, &approver, other, &DeleteRequest { reason: "Mistake".into(), version: 1 }).await.unwrap();
        assert_eq!(audits(&txn, "DELETE").await, 1, "the delete is one audit row with the reason sealed");

        // An imported project is never deleted, but its name can still be edited.
        let imported: Uuid = txn
            .query_one(stmt("INSERT INTO bmp_projects (source_id, origin, name) VALUES ('p_src_1', 'import', 'From BMP') RETURNING id", vec![]))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "id")
            .unwrap();
        assert!(matches!(delete_project(&txn, &approver, imported, &delete(1)).await, Err(AppError::Conflict(m)) if m.contains("BMP backup")));
        edit_project(&txn, &editor, imported, &edit(1, "Renamed")).await.unwrap();

        // Maytungkulin and the owner never get any of the four, even when ticked (D-76).
        for role in [UserRole::Maytungkulin, UserRole::VipClient] {
            let ticked = who(role, &[Permission::AccessFinancial, Permission::ViewFinancial, Permission::EditFinancial, Permission::ApproveFinancial], actor);
            assert!(matches!(create_project(&txn, &ticked, &project("No")).await, Err(AppError::Forbidden(_))), "{role:?} cannot create");
            assert!(matches!(delete_project(&txn, &ticked, id, &delete(2)).await, Err(AppError::Forbidden(_))), "{role:?} cannot delete");
        }
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn the_boq_keeps_one_order_renumbers_and_moves_only_the_moved_version() {
        let Some(db) = crate::testdb::connect().await else { return };
        let (txn, Some(actor)) = start(&db).await else { return };
        let editor = who(UserRole::OfficeAdmin, &[Permission::ViewFinancial, Permission::EditFinancial], actor);
        let approver = who(UserRole::OfficeAdmin, &[Permission::ViewFinancial, Permission::EditFinancial, Permission::ApproveFinancial], actor);
        let p = create_project(&txn, &editor, &project("Boq")).await.unwrap();

        let a = insert_boq(&txn, &editor, p, None, &item("A", "2", "10")).await.unwrap();
        let b = insert_boq(&txn, &editor, p, None, &item("B", "1", "1")).await.unwrap();
        let c = insert_boq(&txn, &editor, p, None, &item("C", "1", "1")).await.unwrap();
        let d = insert_boq(&txn, &editor, p, Some(0), &item("D", "1", "1")).await.unwrap();
        insert_boq(&txn, &editor, p, Some(2), &item("E", "1", "1")).await.unwrap();
        assert_eq!(audits(&txn, "CREATE").await, 6, "one CREATE row for the project and one per insert");
        let rows = boq_rows(&txn, p).await.unwrap();
        assert_eq!(names(&rows), vec!["D", "A", "E", "B", "C"]);
        assert_eq!(rows.iter().map(|r| r.sort_order).collect::<Vec<_>>(), (1..=5).map(Some).collect::<Vec<_>>(), "1..n, no gaps or repeats");
        assert_eq!(rows.iter().find(|r| r.id == a).unwrap().total.as_ref().unwrap().cents, 2_000, "the total is 2 x 10, computed here");

        // A move: A goes to place 3. Only A's version moves; the others keep theirs.
        move_boq(&txn, &editor, a, &MoveRequest { to: 3, version: 1 }).await.unwrap();
        let rows = boq_rows(&txn, p).await.unwrap();
        assert_eq!(names(&rows), vec!["D", "E", "B", "A", "C"]);
        assert_eq!(rows.iter().map(|r| (r.name.as_str(), r.version)).collect::<Vec<_>>(), vec![("D", 1), ("E", 1), ("B", 1), ("A", 2), ("C", 1)]);
        assert!(matches!(move_boq(&txn, &editor, a, &MoveRequest { to: 0, version: 1 }).await, Err(AppError::Conflict(_))), "A's version moved, so an old move is stale");

        // A duplicate goes right after its original; the copy is named and priced by the same rule.
        let copy = duplicate_boq(&txn, &editor, b).await.unwrap();
        assert_eq!(names(&boq_rows(&txn, p).await.unwrap()), vec!["D", "E", "B", "B (copy)", "A", "C"]);
        assert_eq!(boq_row(&txn, copy).await.unwrap().status, BoqStatus::Pending);

        // An edit checks the item's version and reruns the rule.
        let edit = |version: i32, price: &str| BoqUpdate { version, item: item("A", "2", price) };
        assert!(matches!(edit_boq(&txn, &editor, a, &edit(1, "10")).await, Err(AppError::Conflict(_))));
        assert!(matches!(edit_boq(&txn, &editor, a, &edit(2, "0")).await, Err(AppError::BadRequest(_))), "a zero price is refused");
        edit_boq(&txn, &editor, a, &edit(2, "12.5")).await.unwrap();
        assert_eq!(boq_row(&txn, a).await.unwrap().total.unwrap().cents, 2_500);

        // A purchase links B: B is Purchased, and B cannot be deleted while linked.
        let pur: Uuid = txn
            .query_one(stmt(
                "INSERT INTO bmp_purchases (origin, project_id, item_name, stage, actual_cents, full_includes_charges) VALUES ('native', $1, 'Cement', 'paid', 100, false) RETURNING id",
                vec![p.into()],
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "id")
            .unwrap();
        txn.execute(stmt("INSERT INTO bmp_purchase_boq (purchase_id, boq_item_id, project_id) VALUES ($1, $2, $3)", vec![pur.into(), b.into(), p.into()])).await.unwrap();
        assert_eq!(boq_row(&txn, b).await.unwrap().status, BoqStatus::Purchased);
        assert!(matches!(delete_boq(&txn, &approver, b, &DeleteRequest { reason: "x".into(), version: 1 }).await, Err(AppError::Conflict(m)) if m == "1 purchase links to it, so it can't be deleted."));
        delete_boq(&txn, &approver, c, &DeleteRequest { reason: "Not needed".into(), version: 1 }).await.unwrap();
        assert_eq!(names(&boq_rows(&txn, p).await.unwrap()), vec!["D", "E", "B", "B (copy)", "A"]);
        assert!(matches!(delete_boq(&txn, &editor, d, &DeleteRequest { reason: "x".into(), version: 1 }).await, Err(AppError::Forbidden(_))));
        assert_eq!(audits(&txn, "DELETE").await, 1);
        assert_eq!(audits(&txn, "UPDATE").await, 2, "one move and one edit, one row each");
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn an_imported_item_keeps_its_source_and_its_edit_survives_a_reimport() {
        let Some(db) = crate::testdb::connect().await else { return };
        let (txn, Some(actor)) = start(&db).await else { return };
        let editor = who(UserRole::OfficeAdmin, &[Permission::ViewFinancial, Permission::EditFinancial], actor);
        let sha = format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(FIXTURE.as_bytes()));
        let opts = financial_import_options(sha);
        crate::services::financial_import::import_in(&txn, FIXTURE.as_bytes(), "synthetic.json", &opts).await.unwrap();
        let row = txn.query_one(stmt("SELECT id, project_id FROM bmp_boq_items WHERE origin = 'import' ORDER BY source_id LIMIT 1", vec![])).await.unwrap().unwrap();
        let (id, project): (Uuid, Uuid) = (row.try_get("", "id").unwrap(), row.try_get("", "project_id").unwrap());
        let before = boq_row(&txn, id).await.unwrap();

        edit_boq(&txn, &editor, id, &BoqUpdate { version: 1, item: item("Edited by hand", "3", "100") }).await.unwrap();
        assert_eq!(audits(&txn, "UPDATE").await, 1, "an imported item's edit is one audit row, like any other write");
        let items_before = scalar_count(&txn, "bmp_boq_items").await;
        crate::services::financial_import::import_in(&txn, FIXTURE.as_bytes(), "synthetic.json", &opts_again()).await.unwrap();
        assert_eq!(scalar_count(&txn, "bmp_boq_items").await, items_before, "a re-import adds no item");
        let after = boq_row(&txn, id).await.unwrap();
        assert_eq!((after.name.as_str(), after.origin.as_str(), after.version), ("Edited by hand", "import", 2), "the edit is kept, the origin stays import");
        assert_eq!(after.total.unwrap().cents, 30_000);
        assert_ne!(before.name, after.name);
        let in_project: i64 = txn.query_one(stmt("SELECT count(*) AS n FROM bmp_boq_items WHERE project_id = $1", vec![project.into()])).await.unwrap().unwrap().try_get("", "n").unwrap();
        assert_eq!(boq_rows(&txn, project).await.unwrap().len() as i64, in_project, "the list holds every item of the project");
        txn.rollback().await.unwrap();
    }

    fn financial_import_options(sha: String) -> crate::services::financial_import::Options {
        crate::services::financial_import::Options { commit: true, approved_sha256: Some(sha), upload_dir: None, actor: None }
    }

    fn opts_again() -> crate::services::financial_import::Options {
        let sha = format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(FIXTURE.as_bytes()));
        financial_import_options(sha)
    }

    async fn scalar_count(db: &impl ConnectionTrait, table: &str) -> i64 {
        db.query_one(stmt(&format!("SELECT count(*) AS n FROM {table}"), vec![])).await.unwrap().unwrap().try_get("", "n").unwrap()
    }
}
