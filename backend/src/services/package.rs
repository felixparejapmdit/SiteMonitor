//! Encrypted database packages for moving a whole SiteMonitor between
//! machines without GitHub: the estate (map, zones, projects, reports, photos,
//! equipment, schedule, settings), the workforce (personnel, every list, the
//! clinic) and the uploaded files, in one file encrypted with a passphrase
//! (the `.agwcz` envelope: PBKDF2-HMAC-SHA256 600,000 rounds + AES-256-GCM).
//!
//! Accounts travel only as history (id, name, role, phone, username, zones; no
//! password, permissions or sign-in state), so who reported or moved what still
//! points at someone. Restoring never grants sign-in: an account with this
//! installation's id stays as it is here; any other is added deactivated with
//! no password, under its own id. Nothing is matched by username. A full
//! recovery with working accounts is a database-level restore (pg_dump /
//! pg_restore), which needs access to the database server itself.

use std::collections::HashSet;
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
    "job_order_requests",
];

/// Older package schemas that restore safely into this one: the newer columns
/// are additive and nullable or have a default (a restore names only the columns
/// a package carries, so the others take their defaults), and workspaces are
/// reclassified after restoring.
const RESTORABLE_OLDER: &[&str] = &["m20261120_000009_username", "m20261126_000010_worker_deployment", "m20261202_000011_workspaces", "m20261203_000012_maintenance_foundation", "m20261204_000013_inspections_concerns", "m20261205_000014_work_orders", "m20261206_000015_preventive_assets", "m20261207_000016_incidents", "m20261208_000017_alerts_snapshots", "m20261209_000018_maintenance_fixes", "m20261210_000019_first_time_setup", "m20261211_000020_appearance"];

fn stmt(sql: &str, values: Vec<sea_orm::Value>) -> Statement {
    Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, values)
}

async fn rows_of<C: ConnectionTrait>(db: &C, table: &str) -> AppResult<Value> {
    // Table names come only from the fixed lists above.
    let row = db.query_one(stmt(&format!("SELECT COALESCE(jsonb_agg(to_jsonb(x)), '[]'::jsonb) AS j FROM {table} x"), vec![])).await?;
    Ok(row.and_then(|r| r.try_get::<Value>("", "j").ok()).unwrap_or(json!([])))
}

/// The accounts as history only: who they are, never how they sign in or what
/// they may do (no password hash, permissions or sign-in state).
async fn account_history<C: ConnectionTrait>(db: &C) -> AppResult<Value> {
    let row = db
        .query_one(stmt(
            "SELECT COALESCE(jsonb_agg(jsonb_build_object('id', id, 'name', name, 'role', role, 'phone', phone,
                    'username', username, 'assigned_area_ids', assigned_area_ids)), '[]'::jsonb) AS j FROM users",
            vec![],
        ))
        .await?;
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
        "users": account_history(db).await?, "tables": tables,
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
    /// Package accounts not found here, added deactivated with no password (history only).
    pub accounts_added: usize,
    /// Of those, how many took a new username because theirs was taken here.
    pub accounts_renamed: usize,
    pub workers: usize,
    pub files: usize,
}

/// Replaces the estate, the workforce and the uploaded files with a package's.
/// Local login accounts are kept; a workforce snapshot is taken first.
pub async fn restore(db: &DatabaseConnection, upload_dir: &Path, pkg: Value) -> AppResult<Restored> {
    if pkg["format"] != FORMAT {
        return Err(AppError::bad("This file isn't a Service 5 Management database package."));
    }
    let here = schema(db).await?;
    let theirs = pkg["schema"].as_str().unwrap_or_default();
    if theirs != here && !RESTORABLE_OLDER.contains(&theirs) {
        return Err(AppError::bad("This package was made by a different version of Service 5 Management. Update both machines to the same version first."));
    }
    let txn = db.begin().await?;
    // Accounts never bring sign-in access. One with a local account's id stays
    // as it is here (only its zones come with the restored map); any other is
    // added deactivated, with no password and no permission changes, under its
    // own id so its records keep their names. Nothing is matched by username.
    let local = txn.query_all(stmt("SELECT id, lower(username) AS username FROM users", vec![])).await?;
    let local_ids: HashSet<Uuid> = local.iter().filter_map(|r| r.try_get("", "id").ok()).collect();
    let mut taken: HashSet<String> = local.iter().filter_map(|r| r.try_get("", "username").ok()).collect();
    let (mut added, mut renamed) = (0, 0);
    for u in pkg["users"].as_array().into_iter().flatten() {
        let damaged = || AppError::bad("The package has a damaged account.");
        let id = u["id"].as_str().and_then(|s| Uuid::parse_str(s).ok()).ok_or_else(damaged)?;
        if local_ids.contains(&id) {
            txn.execute(stmt("UPDATE users SET assigned_area_ids = $2 WHERE id = $1", vec![id.into(), u["assigned_area_ids"].clone().into()])).await?;
            continue;
        }
        let role: shared::UserRole = serde_json::from_value(u["role"].clone()).map_err(|_| damaged())?;
        // Packages made before usernames carry an email: its first part is the username.
        let wanted = u["username"].as_str().map(str::to_string).unwrap_or_else(|| u["email"].as_str().unwrap_or("").split('@').next().unwrap_or("").to_string());
        let wanted = match wanted.trim().to_lowercase() {
            w if w.is_empty() => "former-account".to_string(),
            w => w,
        };
        let username = (1..).map(|n: u32| if n == 1 { wanted.clone() } else { format!("{wanted}-{n}") }).find(|c| !taken.contains(c)).unwrap_or_default();
        if username != wanted {
            renamed += 1;
        }
        taken.insert(username.clone());
        txn.execute(stmt(
            "INSERT INTO users (id, name, role, phone, username, assigned_area_ids, is_active, password_hash, must_change_password, permission_overrides)
             VALUES ($1, $2, $3, $4, $5, $6, FALSE, NULL, FALSE, '{}'::jsonb)",
            vec![
                id.into(),
                u["name"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or("Former account").to_string().into(),
                crate::convert::enc(&role).into(),
                u["phone"].as_str().unwrap_or("").to_string().into(),
                username.into(),
                (if u["assigned_area_ids"].is_array() { u["assigned_area_ids"].clone() } else { json!([]) }).into(),
            ],
        ))
        .await?;
        added += 1;
    }
    txn.execute_unprepared(&format!("TRUNCATE {}", TABLES.iter().rev().cloned().collect::<Vec<_>>().join(", "))).await?;
    let mut report = vec![];
    for t in TABLES {
        let rows = pkg["tables"][*t].as_array().cloned().unwrap_or_default();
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
    Ok(Restored { tables: report, accounts_added: added, accounts_renamed: renamed, workers, files })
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
