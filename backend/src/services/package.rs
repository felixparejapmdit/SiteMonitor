//! Encrypted database packages for moving a whole SiteMonitor between
//! machines without GitHub: the estate (map, zones, projects, reports, photos,
//! equipment, schedule, settings), the workforce (personnel, every list, the
//! clinic) and the uploaded files, in one file encrypted with a passphrase
//! (the `.agwcz` envelope: PBKDF2-HMAC-SHA256 600,000 rounds + AES-256-GCM).
//!
//! Login accounts travel too, so who reported or moved what still points at
//! someone, but restoring never replaces a local account: package accounts are
//! matched by id, then by username, and only missing ones are added.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use chrono::Utc;
use sea_orm::{AccessMode, ConnectionTrait, DatabaseBackend, DatabaseConnection, IsolationLevel, Statement, TransactionTrait};
use serde_json::{json, Map, Value};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::services::workforce;

pub const FORMAT: &str = "sitemonitor-package";

/// Estate tables in the order they can be put back (parents before children).
const TABLES: &[&str] = &[
    "base_map_versions",
    "spatial_areas",
    "work_items",
    "project_phases",
    "assets",
    "estate_agenda_items",
    "equipment_reservations",
    "asset_transfer_logs",
    "manpower_ledger_entries",
    "decision_alerts",
    "site_photos",
    "photo_call_outs",
    "timeline_event_records",
    "executive_handover_reports",
    "notifications",
    "domain_reviews",
    "domain_changes",
    // Maintenance, parents before children.
    "maint_monitor_assignments",
    "maint_templates",
    "maint_schedules",
    "maint_occurrences",
    "maint_serials",
    "maint_forms",
    "maint_form_events",
    "maint_concern_details",
    "maint_concern_events",
    "maint_inspections",
    "maint_inspection_answers",
    "maint_work_orders",
    "maint_work_order_issues",
    "maint_work_assignees",
    "maint_work_logs",
    "maint_work_materials",
    "maint_verifications",
    "maint_work_events",
    "maint_asset_profiles",
    "maint_reading_limits",
    "maint_readings",
    "maint_service_records",
    "maint_pm_plans",
    "maint_pm_occurrences",
    "maint_incidents",
    "maint_incident_responders",
    "maint_incident_events",
    "maint_turnovers",
    "maint_alerts",
    "maint_report_snapshots",
    "maint_consolidations",
];

/// Older package schemas that restore safely into this one: the newer columns
/// are additive and nullable or have a default (a restore names only the columns
/// a package carries, so the others take their defaults), and workspaces are
/// reclassified after restoring.
const RESTORABLE_OLDER: &[&str] = &["m20261120_000009_username", "m20261126_000010_worker_deployment", "m20261202_000011_workspaces", "m20261203_000012_maintenance_foundation", "m20261204_000013_inspections_concerns", "m20261205_000014_work_orders", "m20261206_000015_preventive_assets", "m20261207_000016_incidents", "m20261208_000017_alerts_snapshots"];

/// Columns that point at a login account.
/// Columns that record an account: rewritten to the local account when a
/// package account matched a local one (a JSON list of accounts is rewritten item by item).
const USER_REFS: &[(&str, &str)] = &[
    ("manpower_ledger_entries", "logged_by"),
    ("decision_alerts", "reported_by"),
    ("asset_transfer_logs", "moved_by"),
    ("site_photos", "uploaded_by"),
    ("domain_reviews", "decided_by"),
    ("domain_changes", "changed_by"),
    ("maint_monitor_assignments", "approved_by"),
    ("maint_monitor_assignments", "created_by"),
    ("maint_templates", "created_by"),
    ("maint_templates", "published_by"),
    ("maint_schedules", "created_by"),
    ("maint_forms", "issued_by"),
    ("maint_form_events", "actor"),
    ("maint_concern_details", "encoded_by"),
    ("maint_concern_events", "actor"),
    ("maint_inspections", "encoded_by"),
    ("maint_inspections", "reviewed_by"),
    ("maint_inspections", "encoders"),
    ("maint_work_orders", "created_by"),
    ("maint_work_orders", "completed_by"),
    ("maint_work_orders", "cancel_approved_by"),
    ("maint_work_logs", "recorded_by"),
    ("maint_work_materials", "recorded_by"),
    ("maint_verifications", "recorded_by"),
    ("maint_work_events", "actor"),
    ("maint_reading_limits", "recorded_by"),
    ("maint_readings", "recorded_by"),
    ("maint_service_records", "recorded_by"),
    ("maint_pm_plans", "approved_by"),
    ("maint_pm_plans", "created_by"),
    ("maint_pm_occurrences", "recorded_by"),
    ("maint_incidents", "created_by"),
    ("maint_incident_events", "actor"),
    ("maint_turnovers", "created_by"),
    ("maint_turnovers", "acknowledged_by"),
    ("maint_alerts", "acknowledged_by"),
    ("maint_alerts", "snoozed_by"),
    ("maint_report_snapshots", "taken_by"),
    ("maint_report_snapshots", "approved_by"),
    ("maint_consolidations", "recorded_by"),
];

fn stmt(sql: &str, values: Vec<sea_orm::Value>) -> Statement {
    Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, values)
}

async fn rows_of<C: ConnectionTrait>(db: &C, table: &str) -> AppResult<Value> {
    // Table names come only from the fixed lists above.
    let row = db.query_one(stmt(&format!("SELECT COALESCE(jsonb_agg(to_jsonb(x)), '[]'::jsonb) AS j FROM {table} x"), vec![])).await?;
    Ok(row.and_then(|r| r.try_get::<Value>("", "j").ok()).unwrap_or(json!([])))
}

/// Puts back a table's package rows naming only the table columns they carry,
/// so a column added since the package was made gets its default, not NULL.
fn insert_rows_sql(table: &str, columns: &[String], rows: &[Value]) -> String {
    let quote = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let cols = columns.iter().filter(|c| rows.iter().any(|r| r.get(c.as_str()).is_some())).map(|c| quote(c)).collect::<Vec<_>>().join(", ");
    let t = quote(table);
    format!("INSERT INTO {t} ({cols}) SELECT {cols} FROM jsonb_populate_recordset(NULL::{t}, $1)")
}

async fn schema<C: ConnectionTrait>(db: &C) -> AppResult<String> {
    let row = db.query_one(stmt("SELECT version FROM seaql_migrations ORDER BY version DESC LIMIT 1", vec![])).await?;
    Ok(row.and_then(|r| r.try_get::<String>("", "version").ok()).unwrap_or_default())
}

fn walk(dir: &Path, base: &Path, out: &mut Map<String, Value>) -> std::io::Result<()> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Ok(()) };
    for e in entries {
        let p = e?.path();
        if p.is_dir() {
            walk(&p, base, out)?;
        } else if let Ok(rel) = p.strip_prefix(base) {
            let key = rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
            out.insert(key, json!(B64.encode(std::fs::read(&p)?)));
        }
    }
    Ok(())
}

/// Everything, unencrypted (the caller encrypts it with the passphrase).
pub async fn build(db: &DatabaseConnection, upload_dir: &Path) -> AppResult<Value> {
    // One consistent read: a write while the package is made can't split a parent from its rows.
    let snap = db.begin_with_config(Some(IsolationLevel::RepeatableRead), Some(AccessMode::ReadOnly)).await?;
    let db = &snap;
    let mut tables = Map::new();
    for t in TABLES.iter().chain(["estate_settings"].iter()) {
        tables.insert(t.to_string(), rows_of(db, t).await?);
    }
    let mut uploads = Map::new();
    walk(upload_dir, upload_dir, &mut uploads).map_err(|e| AppError::bad(format!("Could not read the uploaded files: {e}")))?;
    Ok(json!({
        "format": FORMAT, "version": 1, "createdAt": Utc::now().to_rfc3339(), "schema": schema(db).await?,
        "users": rows_of(db, "users").await?, "tables": tables,
        "workforce": workforce::export(db).await?, "uploads": uploads,
    }))
}

/// A relative upload path that stays inside the upload folder.
fn safe_path(base: &Path, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel);
    if rel.is_empty() || p.is_absolute() || p.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    Some(base.join(p))
}

/// What a restore did.
#[derive(serde::Serialize)]
pub struct Restored {
    pub tables: Vec<(String, usize)>,
    pub accounts_added: usize,
    pub workers: usize,
    pub files: usize,
}

/// Replaces the estate, the workforce and the uploaded files with a package's.
/// Local login accounts are kept; a workforce snapshot is taken first.
pub async fn restore(db: &DatabaseConnection, upload_dir: &Path, pkg: Value) -> AppResult<Restored> {
    if pkg["format"] != FORMAT {
        return Err(AppError::bad("This file isn't a SiteMonitor database package."));
    }
    let here = schema(db).await?;
    let theirs = pkg["schema"].as_str().unwrap_or_default();
    if theirs != here && !RESTORABLE_OLDER.contains(&theirs) {
        return Err(AppError::bad("This package was made by a different version of SiteMonitor. Update both machines to the same version first."));
    }
    let txn = db.begin().await?;
    // Accounts: keep every local one; match package ones by id, then username.
    let local = txn.query_all(stmt("SELECT id, lower(username) AS username FROM users", vec![])).await?;
    let by_id: Vec<Uuid> = local.iter().filter_map(|r| r.try_get("", "id").ok()).collect();
    let by_username: HashMap<String, Uuid> = local.iter().filter_map(|r| Some((r.try_get::<String>("", "username").ok()?, r.try_get::<Uuid>("", "id").ok()?))).collect();
    let mut map: HashMap<String, String> = HashMap::new();
    let mut added = 0;
    for u in pkg["users"].as_array().into_iter().flatten() {
        let id = u["id"].as_str().and_then(|s| Uuid::parse_str(s).ok()).ok_or_else(|| AppError::bad("The package has a damaged account."))?;
        // Packages made before usernames carry an email: its first part is the username.
        let mut u = u.clone();
        if u.get("username").is_none() {
            let from_email = u["email"].as_str().unwrap_or("").split('@').next().unwrap_or("").to_lowercase();
            u["username"] = json!(from_email);
        }
        let u = &u;
        let username = u["username"].as_str().unwrap_or("").to_lowercase();
        if by_id.contains(&id) {
            // Same account: its zones come with the restored map.
            txn.execute(stmt("UPDATE users SET assigned_area_ids = $2 WHERE id = $1", vec![id.into(), u["assigned_area_ids"].clone().into()])).await?;
        } else if let Some(local_id) = by_username.get(&username) {
            map.insert(id.to_string(), local_id.to_string());
            txn.execute(stmt("UPDATE users SET assigned_area_ids = $2 WHERE id = $1", vec![(*local_id).into(), u["assigned_area_ids"].clone().into()])).await?;
        } else {
            txn.execute(stmt("INSERT INTO users SELECT * FROM jsonb_populate_record(NULL::users, $1)", vec![u.clone().into()])).await?;
            added += 1;
        }
    }
    txn.execute_unprepared(&format!("TRUNCATE {}", TABLES.iter().rev().cloned().collect::<Vec<_>>().join(", "))).await?;
    let mut report = vec![];
    for t in TABLES {
        let mut rows = pkg["tables"][*t].as_array().cloned().unwrap_or_default();
        for (_, col) in USER_REFS.iter().filter(|(table, _)| table == t) {
            for r in rows.iter_mut() {
                let remapped = match &r[*col] {
                    Value::String(from) => map.get(from.as_str()).map(|to| json!(to)),
                    Value::Array(items) => Some(Value::Array(
                        items.iter().map(|v| v.as_str().and_then(|from| map.get(from)).map(|to| json!(to)).unwrap_or_else(|| v.clone())).collect(),
                    )),
                    _ => None,
                };
                if let Some(v) = remapped {
                    r[*col] = v;
                }
            }
        }
        if !rows.is_empty() {
            let columns = txn
                .query_all(stmt(
                    "SELECT column_name::text AS c FROM information_schema.columns WHERE table_schema = current_schema() AND table_name = $1 ORDER BY ordinal_position",
                    vec![(*t).into()],
                ))
                .await?
                .iter()
                .map(|r| r.try_get::<String>("", "c"))
                .collect::<Result<Vec<_>, _>>()?;
            txn.execute(stmt(&insert_rows_sql(t, &columns, &rows), vec![Value::Array(rows.clone()).into()])).await?;
        }
        report.push((t.to_string(), rows.len()));
    }
    if let Some(s) = pkg["tables"]["estate_settings"].as_array().and_then(|a| a.first()) {
        txn.execute_unprepared("DELETE FROM estate_settings").await?;
        txn.execute(stmt("INSERT INTO estate_settings SELECT * FROM jsonb_populate_record(NULL::estate_settings, $1)", vec![s.clone().into()])).await?;
    }
    crate::services::domains::reconcile(&txn).await?;
    txn.commit().await?;

    // The workforce, through the usual importer (snapshot first; stored encrypted).
    workforce::snapshot(db, "before restoring a database package").await?;
    db.execute_unprepared("DELETE FROM workforce_records; DELETE FROM workers").await?;
    let n = workforce::normalize(pkg["workforce"].clone())?;
    let workers = n.workers.len();
    workforce::import(db, n, shared::api::ImportMode::Merge, true, &serde_json::Map::new()).await?;

    // Uploaded files.
    let mut files = 0;
    if upload_dir.exists() {
        for entry in std::fs::read_dir(upload_dir).map_err(|e| AppError::bad(e.to_string()))? {
            let p = entry.map_err(|e| AppError::bad(e.to_string()))?.path();
            let _ = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
        }
    }
    for (rel, data) in pkg["uploads"].as_object().into_iter().flatten() {
        let Some(path) = safe_path(upload_dir, rel) else { continue };
        let bytes = B64.decode(data.as_str().unwrap_or("")).map_err(|_| AppError::bad("The package has a damaged file."))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| AppError::bad(e.to_string()))?;
        }
        std::fs::write(&path, bytes).map_err(|e| AppError::bad(e.to_string()))?;
        files += 1;
    }
    Ok(Restored { tables: report, accounts_added: added, workers, files })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_paths_cannot_escape_the_folder() {
        let base = Path::new("/data/uploads");
        assert!(safe_path(base, "photos/a.jpg").is_some());
        assert!(safe_path(base, "../keys/personnel.key").is_none());
        assert!(safe_path(base, "/etc/passwd").is_none());
        assert!(safe_path(base, "photos/../../x").is_none());
        assert!(safe_path(base, "").is_none());
    }

    #[test]
    fn restore_inserts_only_the_columns_a_package_carries() {
        let columns: Vec<String> = ["id", "kind", "revision", "values"].map(String::from).to_vec();
        // Made before `revision` existed, with a key this build no longer has.
        let rows = vec![json!({ "id": "a", "kind": "Night", "values": {}, "dropped": 1 })];
        assert_eq!(
            insert_rows_sql("maint_report_snapshots", &columns, &rows),
            r#"INSERT INTO "maint_report_snapshots" ("id", "kind", "values") SELECT "id", "kind", "values" FROM jsonb_populate_recordset(NULL::"maint_report_snapshots", $1)"#
        );
        assert!(insert_rows_sql("t", &["a\"b".into()], &[json!({ "a\"b": 1 })]).starts_with(r#"INSERT INTO "t" ("a""b")"#));
    }
}
