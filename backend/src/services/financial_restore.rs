//! The audit-trail read and the undo of a delete (Phase 16A; BMP-334-03, 342, 289-03, 056-05, 888-C5, 928-H06; D-88, D-89).
//!
//! `audit_page` is a read (View). `restore` brings back a project, BOQ item, purchase or income that this
//! server deleted, from the sealed copy its DELETE row kept: the same ids, `created_at` and `created_by`,
//! `version` = the old version + 1. The audit table has no RESTORE action, so a restore is one CREATE row
//! with the reason "Undo of a delete" and `restored_from` naming the event. All or nothing: the caller's
//! transaction rolls back on any refusal.

use chrono::{DateTime, NaiveDate, Utc};
use sea_orm::ConnectionTrait;
use serde_json::{json, Value};
use uuid::Uuid;

use shared::financial::PurchaseRow;
use shared::financial_ledger::{AuditPage, AuditQuery, AuditRow, RestoreReply, RestoreRequest, RestoredRow};
use shared::money::Qty;
use shared::Permission;

use crate::error::{AppError, AppResult};
use crate::services::financial_income;
use crate::services::financial_purchase::{purchase_row, sealed_copy};
use crate::services::financial_write::{audit, item_state, order_of, plain, project_state, reason, sealed_text, stmt, write_order, Entry};
use crate::services::vault;
use crate::state::CurrentUser;

const PAGE: usize = 50;
const ACTIONS: [&str; 7] = ["CREATE", "UPDATE", "DELETE", "IMPORT", "RESOLVE", "CLOSEOUT", "REOPEN"];
/// The records a restore can bring back, in the order they must come back (a project before what is in it).
const RESTORABLE: [(&str, &str); 4] = [("project", "bmp_projects"), ("boq", "bmp_boq_items"), ("purchase", "bmp_purchases"), ("income", "bmp_incomes")];

fn table_of(entity: &str) -> Option<&'static str> {
    RESTORABLE.iter().find(|(e, _)| *e == entity).map(|(_, t)| *t)
}

fn opened(v: Option<Value>) -> AppResult<Option<Value>> {
    v.map(vault::open).transpose()
}

// ---- the audit trail read ----

fn cursor(text: &str) -> AppResult<(DateTime<Utc>, Uuid)> {
    let bad = || AppError::bad("That page marker isn't valid. Start from the top.");
    let (at, id) = text.split_once('|').ok_or_else(bad)?;
    Ok((DateTime::parse_from_rfc3339(at).map_err(|_| bad())?.with_timezone(&Utc), Uuid::parse_str(id).map_err(|_| bad())?))
}

/// A short name for the record, from its sealed copy.
fn label(entity: &str, copy: Option<&Value>) -> Option<String> {
    let key = match entity {
        "project" | "boq" => "name",
        "purchase" => "item_name",
        "income" => "source",
        "attachment" => "file_name",
        _ => return None,
    };
    copy?.get(key)?.as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string)
}

/// One page of the audit trail, newest first (D-88). The sealed copies themselves are never returned.
pub async fn audit_page(db: &impl ConnectionTrait, me: &CurrentUser, q: &AuditQuery) -> AppResult<AuditPage> {
    me.require(Permission::ViewFinancial)?;
    if q.action.as_deref().is_some_and(|a| !ACTIONS.contains(&a)) {
        return Err(AppError::bad("That isn't a kind of change."));
    }
    let (at, id) = match q.before.as_deref() {
        Some(c) => {
            let (at, id) = cursor(c)?;
            (Some(at), Some(id))
        }
        None => (None, None),
    };
    let rows = db
        .query_all(stmt(
            "SELECT e.id, e.at, e.origin, e.legacy_actor, u.name AS actor_name, e.project_id, p.name AS project_name, e.entity_type, e.entity_id, e.action, \
             e.before_sealed, e.after_sealed, e.reason_sealed \
             FROM bmp_audit_events e LEFT JOIN users u ON u.id = e.actor LEFT JOIN bmp_projects p ON p.id = e.project_id \
             WHERE ($1::uuid IS NULL OR e.project_id = $1) AND ($2::text IS NULL OR e.action = $2) AND ($3::timestamptz IS NULL OR (e.at, e.id) < ($3, $4::uuid)) \
             ORDER BY e.at DESC, e.id DESC LIMIT 51",
            vec![q.project.into(), q.action.clone().into(), at.into(), id.into()],
        ))
        .await?;
    let approver = me.0.can(Permission::ApproveFinancial);
    let mut out = vec![];
    for r in rows.iter().take(PAGE) {
        let (row_id, when): (Uuid, DateTime<Utc>) = (r.try_get("", "id")?, r.try_get("", "at")?);
        let entity: String = r.try_get("", "entity_type")?;
        let entity_id: Option<Uuid> = r.try_get("", "entity_id")?;
        let action: String = r.try_get("", "action")?;
        let (before, after) = (opened(r.try_get("", "before_sealed")?)?, opened(r.try_get("", "after_sealed")?)?);
        let native = r.try_get::<String>("", "origin")? == "native";
        let restorable = match (approver && native && action == "DELETE", table_of(&entity), entity_id) {
            (true, Some(table), Some(record)) => gone_for_good(db, table, record, when, row_id).await?,
            _ => false,
        };
        out.push(AuditRow {
            id: row_id,
            at: when,
            actor: r.try_get::<Option<String>>("", "actor_name")?.or(r.try_get::<Option<String>>("", "legacy_actor")?).filter(|a| !a.trim().is_empty()),
            project_id: r.try_get("", "project_id")?,
            project: r.try_get::<Option<String>>("", "project_name")?.or_else(|| if entity == "project" { label(&entity, before.as_ref()) } else { None }),
            label: label(&entity, after.as_ref().or(before.as_ref())),
            entity_type: entity,
            entity_id,
            action,
            reason: r.try_get::<Option<Value>>("", "reason_sealed")?.map(|v| plain(Some(v))).transpose()?,
            restorable,
        });
    }
    let next = (rows.len() > PAGE).then(|| out.last().map(|l| format!("{}|{}", l.at.to_rfc3339_opts(chrono::SecondsFormat::Micros, true), l.id))).flatten();
    Ok(AuditPage { rows: out, next })
}

/// The record is absent now and this is its latest native delete.
async fn gone_for_good(db: &impl ConnectionTrait, table: &str, record: Uuid, at: DateTime<Utc>, event: Uuid) -> AppResult<bool> {
    let r = db
        .query_one(stmt(
            &format!(
                "SELECT (NOT EXISTS (SELECT 1 FROM {table} WHERE id = $1) AND NOT EXISTS (SELECT 1 FROM bmp_audit_events l WHERE l.entity_id = $1 AND l.action = 'DELETE' \
                 AND l.origin = 'native' AND (l.at, l.id) > ($2, $3::uuid))) AS ok"
            ),
            vec![record.into(), at.into(), event.into()],
        ))
        .await?;
    Ok(r.map(|r| r.try_get::<bool>("", "ok")).transpose()?.unwrap_or(false))
}

// ---- restore ----

struct Event {
    id: Uuid,
    entity: String,
    record: Uuid,
    project: Option<Uuid>,
    copy: Value,
}

const NOTHING: &str = "We found nothing deleted here that can be undone.";
const ONLY_NATIVE: &str = "Only a delete made in this app can be undone.";

async fn event(db: &impl ConnectionTrait, sql: &str, key: Uuid) -> AppResult<Event> {
    let r = db.query_one(stmt(sql, vec![key.into()])).await?.ok_or_else(|| AppError::NotFound(NOTHING.into()))?;
    let (entity, action, origin): (String, String, String) = (r.try_get("", "entity_type")?, r.try_get("", "action")?, r.try_get("", "origin")?);
    let record: Option<Uuid> = r.try_get("", "entity_id")?;
    let copy = opened(r.try_get("", "before_sealed")?)?;
    match (origin == "native" && action == "DELETE" && table_of(&entity).is_some(), record, copy) {
        (true, Some(record), Some(copy)) => Ok(Event { id: r.try_get("", "id")?, entity, record, project: r.try_get("", "project_id")?, copy }),
        _ => Err(AppError::Conflict(ONLY_NATIVE.into())),
    }
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

fn number(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(Value::as_i64)
}

fn day(v: &Value, key: &str) -> Option<NaiveDate> {
    text(v, key).and_then(|t| t.parse().ok())
}

fn moment(v: &Value, key: &str) -> Option<DateTime<Utc>> {
    text(v, key).and_then(|t| DateTime::parse_from_rfc3339(&t).ok()).map(|t| t.with_timezone(&Utc))
}

fn made_by(v: &Value) -> Option<Uuid> {
    text(v, "created_by").and_then(|t| Uuid::parse_str(&t).ok())
}

fn incomplete() -> AppError {
    AppError::Conflict("The saved copy of this record is incomplete, so it can't be restored.".into())
}

async fn require_absent(db: &impl ConnectionTrait, table: &str, id: Uuid) -> AppResult<()> {
    match db.query_one(stmt(&format!("SELECT 1 AS found FROM {table} WHERE id = $1"), vec![id.into()])).await? {
        Some(_) => Err(AppError::Conflict("It's already back.".into())),
        None => Ok(()),
    }
}

async fn require_project(db: &impl ConnectionTrait, project: Uuid) -> AppResult<()> {
    match db.query_one(stmt("SELECT 1 AS found FROM bmp_projects WHERE id = $1", vec![project.into()])).await? {
        Some(_) => Ok(()),
        None => Err(AppError::Conflict("The project it belonged to is gone. Restore the project first.".into())),
    }
}

/// An insert that lost a race for its id is "already back", not a database error.
async fn insert_once(db: &impl ConnectionTrait, sql: &str, values: Vec<sea_orm::Value>) -> AppResult<()> {
    if db.execute(stmt(sql, values)).await?.rows_affected() == 0 {
        return Err(AppError::Conflict("It's already back.".into()));
    }
    Ok(())
}

/// `created_by` only while that account still exists (the column is a foreign key).
const BY: &str = "(SELECT id FROM users WHERE id = ";

async fn restore_project(db: &impl ConnectionTrait, e: &Event) -> AppResult<(Value, i32)> {
    let c = &e.copy;
    let version = number(c, "version").unwrap_or(1) as i32 + 1;
    insert_once(
        db,
        &format!(
            "INSERT INTO bmp_projects (id, origin, version, name, client_sealed, scope, start_date, status, audited_at, closed_at, audited_by_sealed, return_ref_sealed, \
             closeout_notes_sealed, returned_cents, created_at, created_by) VALUES ($1, 'native', $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, {BY}$15)) \
             ON CONFLICT (id) DO NOTHING"
        ),
        vec![
            e.record.into(),
            version.into(),
            text(c, "name").ok_or_else(incomplete)?.into(),
            sealed_text(&text(c, "client").unwrap_or_default())?.into(),
            text(c, "scope").unwrap_or_default().into(),
            day(c, "start_date").into(),
            text(c, "status").unwrap_or_else(|| "active".into()).into(),
            moment(c, "audited_at").into(),
            moment(c, "closed_at").into(),
            sealed_text(&text(c, "auditor").unwrap_or_default())?.into(),
            sealed_text(&text(c, "return_ref").unwrap_or_default())?.into(),
            sealed_text(&text(c, "closeout_notes").unwrap_or_default())?.into(),
            number(c, "returned_cents").into(),
            moment(c, "created_at").unwrap_or_else(Utc::now).into(),
            made_by(c).into(),
        ],
    )
    .await?;
    Ok((project_state(db, e.record).await?.snapshot(), version))
}

async fn restore_boq(db: &impl ConnectionTrait, e: &Event, project: Uuid) -> AppResult<(Value, i32)> {
    let c = &e.copy;
    let version = number(c, "version").unwrap_or(1) as i32 + 1;
    let place = number(c, "sort_order");
    if let Some(p) = place {
        // The list was renumbered when it left; make room at its old place.
        db.execute(stmt("UPDATE bmp_boq_items SET sort_order = sort_order + 1 WHERE project_id = $1 AND sort_order >= $2", vec![project.into(), (p as i32).into()])).await?;
    }
    insert_once(
        db,
        &format!(
            "INSERT INTO bmp_boq_items (id, origin, version, project_id, item_name, category, quantity_e4, unit, est_unit_cents, est_total_cents, sort_order, created_at, created_by) \
             VALUES ($1, 'native', $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, {BY}$12)) ON CONFLICT (id) DO NOTHING"
        ),
        vec![
            e.record.into(),
            version.into(),
            project.into(),
            text(c, "name").ok_or_else(incomplete)?.into(),
            text(c, "category").into(),
            number(c, "quantity_e4").ok_or_else(incomplete)?.into(),
            text(c, "unit").into(),
            number(c, "unit_price_cents").ok_or_else(incomplete)?.into(),
            number(c, "total_cents").ok_or_else(incomplete)?.into(),
            place.map(|p| p as i32).into(),
            moment(c, "created_at").unwrap_or_else(Utc::now).into(),
            made_by(c).into(),
        ],
    )
    .await?;
    let ids = order_of(db, project).await?;
    write_order(db, &ids).await?;
    Ok((item_state(db, e.record).await?.snapshot(), version))
}

/// The names of the linked BOQ items that are gone, from their own delete rows.
async fn missing_items(db: &impl ConnectionTrait, project: Uuid, items: &[Uuid]) -> AppResult<Vec<String>> {
    let mut names = vec![];
    for item in items {
        if db.query_one(stmt("SELECT 1 AS found FROM bmp_boq_items WHERE id = $1 AND project_id = $2", vec![(*item).into(), project.into()])).await?.is_some() {
            continue;
        }
        let r = db
            .query_one(stmt("SELECT before_sealed FROM bmp_audit_events WHERE entity_type = 'boq' AND entity_id = $1 AND action = 'DELETE' ORDER BY at DESC, id DESC LIMIT 1", vec![(*item).into()]))
            .await?;
        let name = match r {
            Some(r) => opened(r.try_get("", "before_sealed")?)?.and_then(|c| text(&c, "name")),
            None => None,
        };
        names.push(name.unwrap_or_else(|| "it links to".into()));
    }
    Ok(names)
}

async fn restore_purchase(db: &impl ConnectionTrait, e: &Event, project: Uuid) -> AppResult<(Value, i32)> {
    let row: PurchaseRow = serde_json::from_value(e.copy.clone()).map_err(|_| incomplete())?;
    let by = made_by(&e.copy);
    let version = row.version + 1;
    let gone = missing_items(db, project, &row.boq_items).await?;
    if !gone.is_empty() {
        let what = if gone.len() == 1 { format!("the BOQ item {}", gone[0]) } else { format!("the BOQ items {}", gone.join(", ")) };
        return Err(AppError::Conflict(format!("Restore {what} first.")));
    }
    let cents = |a: &Option<shared::financial::Amount>| a.as_ref().map(|a| a.cents);
    insert_once(
        db,
        &format!(
            "INSERT INTO bmp_purchases (id, origin, version, project_id, item_name, supplier, actual_cents, discount_cents, stage, delivery_date, down_cents, down_date, \
             full_cents, full_date, full_includes_charges, created_at, created_by) \
             VALUES ($1, 'native', $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, {BY}$16)) ON CONFLICT (id) DO NOTHING"
        ),
        vec![
            row.id.into(),
            version.into(),
            project.into(),
            row.item_name.clone().into(),
            row.supplier.clone().into(),
            cents(&row.actual).unwrap_or(0).into(),
            cents(&row.discount).into(),
            row.stage.unwrap_or(shared::money::Stage::Quote).as_str().into(),
            row.delivery_date.into(),
            cents(&row.down).into(),
            row.down_date.into(),
            cents(&row.full).into(),
            row.full_date.into(),
            row.full_includes_charges.unwrap_or(false).into(),
            row.created_at.into(),
            by.into(),
        ],
    )
    .await?;
    for (n, item) in row.boq_items.iter().enumerate() {
        db.execute(stmt("INSERT INTO bmp_purchase_boq (purchase_id, boq_item_id, project_id, ordinal) VALUES ($1, $2, $3, $4)", vec![row.id.into(), (*item).into(), project.into(), (n as i32).into()])).await?;
    }
    for c in &row.charges {
        db.execute(stmt(
            &format!(
                "INSERT INTO bmp_charges (id, origin, version, purchase_id, project_id, charge_date, description, amount_cents, paid, created_by) \
                 VALUES ($1, 'native', $2, $3, $4, $5, $6, $7, $8, {BY}$9))"
            ),
            vec![c.id.into(), c.version.into(), row.id.into(), project.into(), c.date.into(), c.description.clone().into(), c.amount.cents.into(), c.paid.unwrap_or(true).into(), by.into()],
        ))
        .await?;
    }
    for b in &row.batches {
        let quantity = Qty::parse(&b.quantity).map_err(|_| incomplete())?;
        db.execute(stmt(
            &format!(
                "INSERT INTO bmp_batches (id, origin, version, purchase_id, project_id, quantity_e4, unit, delivery_date, received, created_by) \
                 VALUES ($1, 'native', $2, $3, $4, $5, $6, $7, $8, {BY}$9))"
            ),
            vec![b.id.into(), b.version.into(), row.id.into(), project.into(), quantity.0.into(), b.unit.clone().into(), b.date.into(), b.received.unwrap_or(false).into(), by.into()],
        ))
        .await?;
    }
    Ok((sealed_copy(db, &purchase_row(db, row.id).await?).await?, version))
}

async fn restore_income(db: &impl ConnectionTrait, e: &Event, project: Uuid) -> AppResult<(Value, i32)> {
    let c = &e.copy;
    let version = number(c, "version").unwrap_or(1) as i32 + 1;
    insert_once(
        db,
        &format!(
            "INSERT INTO bmp_incomes (id, origin, version, project_id, amount_cents, income_date, source_sealed, category, notes_sealed, created_at, created_by) \
             VALUES ($1, 'native', $2, $3, $4, $5, $6, $7, $8, $9, {BY}$10)) ON CONFLICT (id) DO NOTHING"
        ),
        vec![
            e.record.into(),
            version.into(),
            project.into(),
            number(c, "amount_cents").ok_or_else(incomplete)?.into(),
            day(c, "date").into(),
            sealed_text(&text(c, "source").unwrap_or_default())?.into(),
            text(c, "category").into(),
            sealed_text(&text(c, "notes").unwrap_or_default())?.into(),
            moment(c, "created_at").unwrap_or_else(Utc::now).into(),
            made_by(c).into(),
        ],
    )
    .await?;
    Ok((financial_income::snapshot(db, e.record).await?, version))
}

/// Brings deleted records back, by audit event or by record id (D-89); all or nothing. Needs Approve.
pub async fn restore(db: &impl ConnectionTrait, me: &CurrentUser, req: &RestoreRequest) -> AppResult<RestoreReply> {
    me.require(Permission::ApproveFinancial)?;
    if req.events.is_empty() == req.records.is_empty() {
        return Err(AppError::bad("Say what to restore: audit events or records, one of the two."));
    }
    let mut events = vec![];
    let mut keys: Vec<Uuid> = req.events.iter().chain(req.records.iter()).copied().collect();
    keys.sort();
    keys.dedup();
    for key in keys {
        events.push(if req.records.is_empty() {
            event(db, "SELECT id, origin, action, entity_type, entity_id, project_id, before_sealed FROM bmp_audit_events WHERE id = $1", key).await?
        } else {
            event(
                db,
                "SELECT id, origin, action, entity_type, entity_id, project_id, before_sealed FROM bmp_audit_events \
                 WHERE entity_id = $1 AND action = 'DELETE' AND origin = 'native' AND entity_type IN ('project', 'boq', 'purchase', 'income') ORDER BY at DESC, id DESC LIMIT 1",
                key,
            )
            .await?
        });
    }
    // A project before what is in it, then a stable order by id.
    events.sort_by_key(|e| (RESTORABLE.iter().position(|(n, _)| *n == e.entity), e.record));
    events.dedup_by_key(|e| e.record);
    // Lock each project that still exists once, in id order (a project being restored has no row to lock yet).
    let mut projects: Vec<Uuid> = events.iter().filter_map(|e| e.project).collect();
    projects.sort();
    projects.dedup();
    for p in projects {
        db.query_one(stmt("SELECT id FROM bmp_projects WHERE id = $1 FOR UPDATE", vec![p.into()])).await?;
    }
    // Every refusal that needs no write comes first, so a refusal leaves nothing half done even before the rollback.
    for e in &events {
        require_absent(db, table_of(&e.entity).ok_or_else(incomplete)?, e.record).await?;
    }
    let mut restored = vec![];
    for e in &events {
        let project = e.project.unwrap_or(e.record);
        if e.entity != "project" {
            require_project(db, project).await?;
        }
        let (after, version) = match e.entity.as_str() {
            "project" => restore_project(db, e).await?,
            "boq" => restore_boq(db, e, project).await?,
            "purchase" => restore_purchase(db, e, project).await?,
            _ => restore_income(db, e, project).await?,
        };
        let mut after = after;
        after["restored_from"] = json!(e.id);
        let entity: &'static str = RESTORABLE.iter().find(|(n, _)| *n == e.entity).map(|(n, _)| *n).ok_or_else(incomplete)?;
        audit(db, me, Entry { entity, id: e.record, project, action: "CREATE", before: None, after: Some(after), reason: Some(reason("Undo of a delete")?) }).await?;
        restored.push(RestoredRow { entity_type: e.entity.clone(), id: e.record, version });
    }
    Ok(RestoreReply { restored })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::financial_income::tests::{day, income_form, purchase_form, setup, Fx};
    use crate::services::financial_income::{create_income, delete_income, income_row};
    use crate::services::financial_purchase::{create_purchase, delete_purchases};
    use crate::services::financial_write::tests::{audits, item, project};
    use crate::services::financial_write::{boq_rows, create_project, delete_boq, delete_project, detail, insert_boq};
    use sea_orm::ConnectionTrait;
    use shared::financial::{BatchInput, BulkDeleteRequest, ChargeInput, DeleteRequest, PurchaseInput, VersionedId};
    use shared::UserRole;

    async fn event_of(fx: &Fx, record: Uuid) -> Uuid {
        fx.txn.query_one(stmt("SELECT id FROM bmp_audit_events WHERE entity_id = $1 AND action = 'DELETE'", vec![record.into()])).await.unwrap().unwrap().try_get("", "id").unwrap()
    }

    fn by_events(events: &[Uuid]) -> RestoreRequest {
        RestoreRequest { events: events.to_vec(), records: vec![] }
    }

    fn by_records(records: &[Uuid]) -> RestoreRequest {
        RestoreRequest { events: vec![], records: records.to_vec() }
    }

    async fn buy(fx: &Fx, name: &str, tweak: impl FnOnce(&mut PurchaseInput)) -> Uuid {
        let mut input = purchase_form(name, "1000", false);
        tweak(&mut input);
        create_purchase(&fx.txn, &fx.editor, fx.project, &input).await.unwrap()
    }

    async fn drop_purchases(fx: &Fx, ids: &[Uuid]) {
        let mut items = vec![];
        for id in ids {
            items.push(VersionedId { id: *id, version: crate::services::financial_purchase::purchase_row(&fx.txn, *id).await.unwrap().version });
        }
        delete_purchases(&fx.txn, &fx.approver, fx.project, &BulkDeleteRequest { items, reason: "Entered twice".into() }).await.unwrap();
    }

    #[tokio::test]
    async fn a_deleted_purchase_comes_back_equal_to_the_original() {
        let Some(fx) = setup().await else { return };
        let link = insert_boq(&fx.txn, &fx.editor, fx.project, None, &item("Tile", "1", "1")).await.unwrap();
        let other = insert_boq(&fx.txn, &fx.editor, fx.project, None, &item("Grout", "1", "1")).await.unwrap();
        let id = buy(&fx, "Cement", |i| {
            i.boq_items = vec![other, link];
            i.charges = vec![ChargeInput { id: None, date: Some(day(3)), description: "Fee".into(), amount: "10".into(), paid: true }];
            i.batches = vec![BatchInput { id: None, quantity: "4".into(), unit: "bags".into(), date: Some(day(4)), received: false }];
        })
        .await;
        let original = crate::services::financial_purchase::purchase_row(&fx.txn, id).await.unwrap();
        drop_purchases(&fx, &[id]).await;
        assert!(matches!(crate::services::financial_purchase::purchase_row(&fx.txn, id).await, Err(AppError::NotFound(_))));
        let event = event_of(&fx, id).await;

        let editor_try = restore(&fx.txn, &fx.editor, &by_events(&[event])).await;
        assert!(matches!(editor_try, Err(AppError::Forbidden(_))), "an editor can't undo a delete");
        let before = audits(&fx.txn, "CREATE").await;
        let reply = restore(&fx.txn, &fx.approver, &by_events(&[event])).await.unwrap();
        assert_eq!(reply.restored, vec![RestoredRow { entity_type: "purchase".into(), id, version: 2 }]);
        let mut back = crate::services::financial_purchase::purchase_row(&fx.txn, id).await.unwrap();
        assert_eq!(back.version, original.version + 1, "version = the old version + 1");
        back.version = original.version;
        assert_eq!(back, original, "the same ids, children, link order and created_at");
        assert_eq!(audits(&fx.txn, "CREATE").await, before + 1, "one CREATE row");
        let rows = fx.txn.query_all(stmt("SELECT after_sealed, reason_sealed FROM bmp_audit_events WHERE entity_id = $1 AND action = 'CREATE'", vec![id.into()])).await.unwrap();
        let undo = rows.iter().find(|r| vault::open(r.try_get("", "after_sealed").unwrap()).unwrap().get("restored_from").is_some()).expect("the restore's own CREATE row");
        let after = vault::open(undo.try_get("", "after_sealed").unwrap()).unwrap();
        assert_eq!(after["restored_from"], json!(event.to_string()));
        assert_eq!(plain(undo.try_get("", "reason_sealed").unwrap()).unwrap(), "Undo of a delete");
        assert!(matches!(restore(&fx.txn, &fx.approver, &by_events(&[event])).await, Err(AppError::Conflict(m)) if m == "It's already back."), "a second restore");
    }

    #[tokio::test]
    async fn a_record_id_finds_its_latest_native_delete_and_a_missing_one_is_a_404() {
        let Some(fx) = setup().await else { return };
        let id = buy(&fx, "Sand", |_| {}).await;
        drop_purchases(&fx, &[id]).await;
        let reply = restore(&fx.txn, &fx.approver, &by_records(&[id])).await.unwrap();
        assert_eq!((reply.restored[0].id, reply.restored[0].version), (id, 2), "the version after the restore, for a redo");
        assert!(matches!(restore(&fx.txn, &fx.approver, &by_records(&[Uuid::new_v4()])).await, Err(AppError::NotFound(_))), "no native DELETE row");
        let alive = buy(&fx, "Gravel", |_| {}).await;
        assert!(matches!(restore(&fx.txn, &fx.approver, &by_records(&[alive])).await, Err(AppError::NotFound(_))), "never deleted");
        assert!(matches!(restore(&fx.txn, &fx.approver, &RestoreRequest::default()).await, Err(AppError::BadRequest(_))), "one list must be filled");
        let both = RestoreRequest { events: vec![Uuid::new_v4()], records: vec![id] };
        assert!(matches!(restore(&fx.txn, &fx.approver, &both).await, Err(AppError::BadRequest(_))), "and only one");
    }

    #[tokio::test]
    async fn a_bulk_delete_comes_back_in_one_request_all_or_nothing() {
        let Some(fx) = setup().await else { return };
        let (a, b, c, d) = (buy(&fx, "A", |_| {}).await, buy(&fx, "B", |_| {}).await, buy(&fx, "C", |_| {}).await, buy(&fx, "D", |_| {}).await);
        drop_purchases(&fx, &[a, b]).await;
        let reply = restore(&fx.txn, &fx.approver, &by_events(&[event_of(&fx, a).await, event_of(&fx, b).await])).await.unwrap();
        assert_eq!(reply.restored.len(), 2, "a bulk delete is one undo step");
        drop_purchases(&fx, &[c, d]).await;
        restore(&fx.txn, &fx.approver, &by_records(&[d])).await.unwrap();
        let mixed = restore(&fx.txn, &fx.approver, &by_events(&[event_of(&fx, c).await, event_of(&fx, d).await])).await;
        assert!(matches!(mixed, Err(AppError::Conflict(m)) if m == "It's already back."), "D is already back");
        assert!(matches!(crate::services::financial_purchase::purchase_row(&fx.txn, c).await, Err(AppError::NotFound(_))), "so C stayed gone");
    }

    #[tokio::test]
    async fn a_boq_item_goes_back_to_its_old_place_and_a_purchase_needs_its_items() {
        let Some(fx) = setup().await else { return };
        let (a, b, c) = (
            insert_boq(&fx.txn, &fx.editor, fx.project, None, &item("A", "1", "1")).await.unwrap(),
            insert_boq(&fx.txn, &fx.editor, fx.project, None, &item("B", "1", "1")).await.unwrap(),
            insert_boq(&fx.txn, &fx.editor, fx.project, None, &item("C", "1", "1")).await.unwrap(),
        );
        delete_boq(&fx.txn, &fx.approver, b, &DeleteRequest { reason: "Not needed".into(), version: 1 }).await.unwrap();
        let reply = restore(&fx.txn, &fx.approver, &by_records(&[b])).await.unwrap();
        assert_eq!((reply.restored[0].entity_type.as_str(), reply.restored[0].version), ("boq", 2));
        let rows = boq_rows(&fx.txn, fx.project).await.unwrap();
        assert_eq!(rows.iter().map(|r| (r.name.as_str(), r.sort_order)).collect::<Vec<_>>(), vec![("A", Some(1)), ("B", Some(2)), ("C", Some(3))]);
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![a, b, c]);

        // A purchase whose item is gone says which one to restore first; both in one request work, item first.
        let rebar = insert_boq(&fx.txn, &fx.editor, fx.project, None, &item("Rebar", "1", "1")).await.unwrap();
        let p = buy(&fx, "Steel", |i| i.boq_items = vec![rebar]).await;
        drop_purchases(&fx, &[p]).await;
        delete_boq(&fx.txn, &fx.approver, rebar, &DeleteRequest { reason: "Gone".into(), version: 1 }).await.unwrap();
        assert!(matches!(restore(&fx.txn, &fx.approver, &by_records(&[p])).await, Err(AppError::Conflict(m)) if m.contains("Restore the BOQ item Rebar first")));
        restore(&fx.txn, &fx.approver, &by_records(&[p, rebar])).await.unwrap();
        assert_eq!(crate::services::financial_purchase::purchase_row(&fx.txn, p).await.unwrap().boq_items, vec![rebar]);
    }

    #[tokio::test]
    async fn an_income_and_an_empty_project_come_back_and_an_old_copy_gets_the_time_now() {
        let Some(fx) = setup().await else { return };
        let id = create_income(&fx.txn, &fx.editor, fx.project, &income_form("750", "Acme")).await.unwrap();
        let original = income_row(&fx.txn, id).await.unwrap();
        delete_income(&fx.txn, &fx.approver, id, &DeleteRequest { reason: "Twice".into(), version: 1 }).await.unwrap();
        restore(&fx.txn, &fx.approver, &by_records(&[id])).await.unwrap();
        let mut back = income_row(&fx.txn, id).await.unwrap();
        assert_eq!(back.version, 2);
        back.version = 1;
        assert_eq!(back, original, "an income comes back without files, otherwise the same");

        let empty = create_project(&fx.txn, &fx.editor, &project("Empty")).await.unwrap();
        delete_project(&fx.txn, &fx.approver, empty, &DeleteRequest { reason: "Mistake".into(), version: 1 }).await.unwrap();
        assert!(matches!(detail(&fx.txn, empty).await, Err(AppError::NotFound(_))));
        let reply = restore(&fx.txn, &fx.approver, &by_records(&[empty])).await.unwrap();
        assert_eq!((reply.restored[0].entity_type.as_str(), reply.restored[0].version), ("project", 2));
        assert_eq!((detail(&fx.txn, empty).await.unwrap().name, audits(&fx.txn, "CREATE").await >= 4), ("Empty".to_string(), true));

        // A project's own purchase can't come back while the project is gone.
        let gone = create_project(&fx.txn, &fx.editor, &project("Gone")).await.unwrap();
        let p = create_purchase(&fx.txn, &fx.editor, gone, &purchase_form("X", "5", false)).await.unwrap();
        let both = BulkDeleteRequest { items: vec![VersionedId { id: p, version: 1 }], reason: "r".into() };
        delete_purchases(&fx.txn, &fx.approver, gone, &both).await.unwrap();
        delete_project(&fx.txn, &fx.approver, gone, &DeleteRequest { reason: "r".into(), version: 1 }).await.unwrap();
        assert!(matches!(restore(&fx.txn, &fx.approver, &by_records(&[p])).await, Err(AppError::Conflict(m)) if m.contains("project")));
        restore(&fx.txn, &fx.approver, &by_records(&[p, gone])).await.unwrap();

        // A copy sealed before the widening has no created_at: it restores with the time now.
        let ghost = Uuid::new_v4();
        let copy = vault::seal(&json!({ "version": 1, "project_id": fx.project, "amount_cents": 5000, "date": "2026-03-01", "source": "Old" })).unwrap();
        fx.txn
            .execute(stmt(
                "INSERT INTO bmp_audit_events (origin, entity_type, entity_id, project_id, action, before_sealed) VALUES ('native', 'income', $1, $2, 'DELETE', $3)",
                vec![ghost.into(), fx.project.into(), copy.into()],
            ))
            .await
            .unwrap();
        restore(&fx.txn, &fx.approver, &by_records(&[ghost])).await.unwrap();
        let old = income_row(&fx.txn, ghost).await.unwrap();
        assert!((Utc::now() - old.created_at).num_seconds().abs() < 60, "created_at is now");
        assert_eq!(old.source.as_deref(), Some("Old"));
    }

    #[tokio::test]
    async fn an_imported_audit_row_is_never_restored() {
        let Some(fx) = setup().await else { return };
        let ghost = Uuid::new_v4();
        let copy = vault::seal(&json!({ "version": 1 })).unwrap();
        let row: Uuid = fx
            .txn
            .query_one(stmt(
                "INSERT INTO bmp_audit_events (origin, source_id, entity_type, entity_id, project_id, action, before_sealed) VALUES ('import', 'a1', 'purchase', $1, $2, 'DELETE', $3) RETURNING id",
                vec![ghost.into(), fx.project.into(), copy.into()],
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "id")
            .unwrap();
        assert!(matches!(restore(&fx.txn, &fx.approver, &by_events(&[row])).await, Err(AppError::Conflict(m)) if m.contains("made in this app")));
        assert!(matches!(restore(&fx.txn, &fx.approver, &by_records(&[ghost])).await, Err(AppError::NotFound(_))), "by record, only a native DELETE counts");
        assert!(matches!(restore(&fx.txn, &fx.approver, &by_events(&[Uuid::new_v4()])).await, Err(AppError::NotFound(_))));
    }

    #[tokio::test]
    async fn the_audit_trail_reads_newest_first_in_pages_with_names_and_reasons() {
        let Some(fx) = setup().await else { return };
        let id = buy(&fx, "Cement", |_| {}).await;
        drop_purchases(&fx, &[id]).await;
        let actor = fx.editor.0.id;
        let name: String = fx.txn.query_one(stmt("SELECT name FROM users WHERE id = $1", vec![actor.into()])).await.unwrap().unwrap().try_get("", "name").unwrap();

        let deletes = audit_page(&fx.txn, &fx.viewer, &AuditQuery { action: Some("DELETE".into()), ..Default::default() }).await.unwrap();
        assert_eq!(deletes.rows.len(), 1);
        let r = &deletes.rows[0];
        assert_eq!((r.label.as_deref(), r.reason.as_deref(), r.actor.as_deref(), r.project.as_deref(), r.entity_type.as_str()), (Some("Cement"), Some("Entered twice"), Some(name.as_str()), Some("Tower"), "purchase"));
        assert!(!r.restorable, "a viewer can't undo");
        let approver = audit_page(&fx.txn, &fx.approver, &AuditQuery { action: Some("DELETE".into()), ..Default::default() }).await.unwrap();
        assert!(approver.rows[0].restorable, "a native DELETE of an absent record, for an approver");
        restore(&fx.txn, &fx.approver, &by_records(&[id])).await.unwrap();
        let after = audit_page(&fx.txn, &fx.approver, &AuditQuery { action: Some("DELETE".into()), ..Default::default() }).await.unwrap();
        assert!(!after.rows[0].restorable, "it is back");

        let vip = who_vip(&fx);
        assert!(audit_page(&fx.txn, &vip, &AuditQuery::default()).await.is_ok(), "a VIP holding See Financial records reads");
        let outsider = crate::services::financial_write::tests::who(UserRole::Maytungkulin, &[Permission::ViewFinancial], actor);
        assert!(matches!(audit_page(&fx.txn, &outsider, &AuditQuery::default()).await, Err(AppError::Forbidden(_))));
        assert!(matches!(audit_page(&fx.txn, &fx.viewer, &AuditQuery { action: Some("NOPE".into()), ..Default::default() }).await, Err(AppError::BadRequest(_))));
        assert!(matches!(audit_page(&fx.txn, &fx.viewer, &AuditQuery { before: Some("x".into()), ..Default::default() }).await, Err(AppError::BadRequest(_))));

        // Pages of 50, newest first, then `next`; one project or all.
        let other = create_project(&fx.txn, &fx.editor, &project("Other")).await.unwrap();
        fx.txn
            .execute(stmt(
                "INSERT INTO bmp_audit_events (at, origin, entity_type, entity_id, project_id, action) SELECT now() - (g || ' seconds')::interval, 'native', 'boq', gen_random_uuid(), $1, 'UPDATE' FROM generate_series(1, 120) g",
                vec![fx.project.into()],
            ))
            .await
            .unwrap();
        let first = audit_page(&fx.txn, &fx.viewer, &AuditQuery { project: Some(fx.project), ..Default::default() }).await.unwrap();
        assert_eq!((first.rows.len(), first.next.is_some()), (50, true));
        assert!(first.rows.windows(2).all(|w| w[0].at >= w[1].at), "newest first");
        let second = audit_page(&fx.txn, &fx.viewer, &AuditQuery { project: Some(fx.project), before: first.next.clone(), ..Default::default() }).await.unwrap();
        assert_eq!(second.rows.len(), 50);
        assert!(second.rows[0].at <= first.rows[49].at && second.rows.iter().all(|r| first.rows.iter().all(|f| f.id != r.id)), "no overlap");
        let third = audit_page(&fx.txn, &fx.viewer, &AuditQuery { project: Some(fx.project), before: second.next.clone(), ..Default::default() }).await.unwrap();
        assert!(third.rows.len() > 0 && third.next.is_none(), "the last page has no next");
        let only_other = audit_page(&fx.txn, &fx.viewer, &AuditQuery { project: Some(other), ..Default::default() }).await.unwrap();
        assert_eq!(only_other.rows.len(), 1, "the other project's own CREATE row");
        let all = audit_page(&fx.txn, &fx.viewer, &AuditQuery::default()).await.unwrap();
        assert!(all.rows.iter().any(|r| r.project_id == Some(other)) || all.next.is_some());
    }

    fn who_vip(fx: &Fx) -> CurrentUser {
        crate::services::financial_write::tests::who(UserRole::VipClient, &[Permission::ViewFinancial], fx.editor.0.id)
    }
}
