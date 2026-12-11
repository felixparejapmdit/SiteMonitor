//! Construction / Maintenance classification of existing records.
//!
//! Projects carry the domain; their schedule items and notices follow them.
//! Capital projects are Construction and routine maintenance is Maintenance
//! with certainty; reactive repairs and deadlines without a project wait in an
//! admin review queue instead of being guessed. Every decision is logged.

use sea_orm::{ConnectionTrait, DatabaseBackend, DatabaseConnection, Statement, TransactionTrait};
use serde_json::Value;
use shared::api::DomainReview;
use shared::Domain;
use uuid::Uuid;

use crate::error::{AppError, AppResult};

fn st(sql: &str, v: Vec<sea_orm::Value>) -> Statement {
    Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, v)
}

/// Fills every domain that follows from an authoritative rule, keeps children
/// in step with their project, and queues what can't be decided. Idempotent:
/// runs at start-up, after sample data and restores, and after classifying.
const RECONCILE: &str = r#"
UPDATE work_items SET domain = 'Construction' WHERE domain IS NULL AND stream = 'CapitalProject';
UPDATE work_items SET domain = 'Maintenance' WHERE domain IS NULL AND stream = 'RoutineMaintenance';
UPDATE estate_agenda_items a SET domain = w.domain FROM work_items w WHERE a.work_item_id = w.id AND a.domain IS DISTINCT FROM w.domain;
UPDATE estate_agenda_items SET domain = 'Maintenance'
    WHERE work_item_id IS NULL AND domain IS NULL AND event_type IN ('RoutineMaintenance', 'IntrusiveMaintenance');
UPDATE notifications n SET domain = w.domain FROM work_items w WHERE n.work_item_id = w.id AND n.domain IS DISTINCT FROM w.domain;
INSERT INTO domain_reviews (table_name, record_id, title, reason)
    SELECT 'work_items', id, title, 'Reactive repair: a construction defect or maintenance work?' FROM work_items WHERE domain IS NULL
    ON CONFLICT (table_name, record_id) DO NOTHING;
INSERT INTO domain_reviews (table_name, record_id, title, reason)
    SELECT 'estate_agenda_items', id, title, 'A deadline with no project: which workspace is it for?'
    FROM estate_agenda_items WHERE domain IS NULL AND work_item_id IS NULL AND event_type = 'TargetDeadline'
    ON CONFLICT (table_name, record_id) DO NOTHING;
DELETE FROM domain_reviews r WHERE r.status = 'Pending' AND r.table_name = 'work_items'
    AND NOT EXISTS (SELECT 1 FROM work_items w WHERE w.id = r.record_id AND w.domain IS NULL);
DELETE FROM domain_reviews r WHERE r.status = 'Pending' AND r.table_name = 'estate_agenda_items'
    AND NOT EXISTS (SELECT 1 FROM estate_agenda_items a WHERE a.id = r.record_id AND a.domain IS NULL);
"#;

pub async fn reconcile<C: ConnectionTrait>(db: &C) -> AppResult<()> {
    db.execute_unprepared(RECONCILE).await?;
    crate::routes::maint::classification::reconcile_projects(db).await?;
    Ok(())
}

/// The review queue, waiting items first.
pub async fn reviews(db: &DatabaseConnection) -> AppResult<Vec<DomainReview>> {
    let rows = db
        .query_all(st("SELECT to_jsonb(r) AS j FROM domain_reviews r ORDER BY (r.status = 'Pending') DESC, r.created_at, r.title", vec![]))
        .await?;
    let mut out = vec![];
    for r in rows {
        let j: Value = r.try_get("", "j")?;
        out.push(serde_json::from_value(j).map_err(|e| AppError::Internal(anyhow::anyhow!("{e}")))?);
    }
    Ok(out)
}

/// An admin gives a project (or a schedule item with no project) its workspace.
/// The change, its reason and who made it are logged; the record's schedule
/// items and notices follow it.
pub async fn classify(db: &DatabaseConnection, table: &str, id: Uuid, to: Domain, reason: &str, by: Uuid) -> AppResult<()> {
    if !Domain::OPERATIONAL.contains(&to) {
        return Err(AppError::bad("Estate work belongs to Construction or Maintenance. Financial projects are kept separately."));
    }
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(AppError::bad("Say why this belongs to that workspace (kept in the history)."));
    }
    // Only these two tables own a domain; the name never reaches SQL otherwise.
    let table = match table {
        "work_items" => "work_items",
        "estate_agenda_items" => "estate_agenda_items",
        _ => return Err(AppError::bad("Only projects and schedule items have a workspace.")),
    };
    let txn = db.begin().await?;
    let row = txn
        .query_one(st(
            &format!(
                "SELECT domain, {} AS linked FROM {table} WHERE id = $1 FOR UPDATE",
                if table == "estate_agenda_items" { "work_item_id IS NOT NULL" } else { "FALSE" }
            ),
            vec![id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::not_found(if table == "work_items" { "project" } else { "schedule item" }))?;
    if row.try_get::<bool>("", "linked")? {
        return Err(AppError::bad("This schedule item follows its project. Classify the project instead."));
    }
    let from: Option<String> = row.try_get("", "domain")?;
    if from.as_deref() != Some(to.as_str()) {
        txn.execute(st(&format!("UPDATE {table} SET domain = $2 WHERE id = $1"), vec![id.into(), to.as_str().into()])).await?;
        txn.execute(st(
            "INSERT INTO domain_changes (id, table_name, record_id, from_domain, to_domain, reason, changed_by) VALUES ($1, $2, $3, $4, $5, $6, $7)",
            vec![Uuid::new_v4().into(), table.into(), id.into(), from.into(), to.as_str().into(), reason.into(), by.into()],
        ))
        .await?;
    }
    txn.execute(st(
        "UPDATE domain_reviews SET status = 'Decided', decided_domain = $3, decided_by = $4, decided_at = now() WHERE table_name = $1 AND record_id = $2",
        vec![table.into(), id.into(), to.as_str().into(), by.into()],
    ))
    .await?;
    reconcile(&txn).await?;
    txn.commit().await?;
    Ok(())
}
