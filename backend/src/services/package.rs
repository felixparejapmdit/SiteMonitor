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

/// Older package schemas that restore safely into this one: the newer columns
/// are additive and nullable or have a default (a restore names only the columns
/// a package carries, so the others take their defaults), and workspaces are
/// reclassified after restoring.
const RESTORABLE_OLDER: &[&str] = &["m20261120_000009_username", "m20261126_000010_worker_deployment", "m20261202_000011_workspaces", "m20261203_000012_maintenance_foundation", "m20261204_000013_inspections_concerns", "m20261205_000014_work_orders", "m20261206_000015_preventive_assets", "m20261207_000016_incidents", "m20261208_000017_alerts_snapshots", "m20261209_000018_maintenance_fixes", "m20261210_000019_first_time_setup", "m20261211_000020_appearance", "m20261212_000021_job_order_requests", "m20261213_000022_enum_checks", "m20261214_000023_idempotency_keys", "m20261215_000024_roles_worker_link", "m20261216_000025_profile_requests", "m20261217_000026_job_order_status", "m20261218_000027_maint_indexes", "m20261219_000028_financial_workspace", "m20261220_000029_general_maintenance", "m20261221_000030_residential", "m20261222_000031_residential_work", "m20261223_000032_residential_assets", "m20261224_000033_financial", "m20261225_000034_financial_links", "m20261226_000035_infractions", "m20261227_000036_construction_foundation", "m20261228_000037_portfolio_prefs", "m20261229_000038_construction_reporting", "m20261230_000039_construction_materials"];

fn stmt(sql: &str, values: Vec<sea_orm::Value>) -> Statement {
    Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, values)
}

pub(super) async fn rows_of<C: ConnectionTrait>(db: &C, table: &str) -> AppResult<Value> {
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

pub(super) fn walk(dir: &Path, base: &Path, out: &mut Map<String, Value>) -> std::io::Result<()> {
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
    for t in crate::tables::package().into_iter().chain(["estate_settings"]) {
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
/// Local login accounts are kept; a workforce snapshot is taken first. In
/// production the route has already saved the whole installation to the backups
/// folder (`before-restore`), and refuses the restore if that failed.
pub async fn restore(db: &DatabaseConnection, upload_dir: &Path, pkg: Value) -> AppResult<Restored> {
    if pkg["format"] != FORMAT {
        return Err(AppError::bad("This file isn't a Service 5 Management database package."));
    }
    let here = schema(db).await?;
    let theirs = pkg["schema"].as_str().unwrap_or_default();
    if theirs != here && !RESTORABLE_OLDER.contains(&theirs) {
        return Err(AppError::bad("This package was made by a different version of Service 5 Management. Update both machines to the same version first."));
    }
    // All or nothing: every part is checked and the files are written aside
    // first, the records change in one transaction, and the files are swapped in
    // only after it commits. A damaged package leaves this installation as it was.
    let n = workforce::normalize(pkg["workforce"].clone())?;
    let workers = n.workers.len();
    // Files left aside by an earlier restore that failed may be the only copy of them.
    let previous = beside(upload_dir, "previous");
    let _ = std::fs::remove_dir(&previous); // only when empty
    if previous.exists() {
        return Err(AppError::bad(format!(
            "Nothing was changed: {} still holds files from an earlier restore. Put them back in {} (or set them aside), then try again.",
            previous.display(),
            upload_dir.display()
        )));
    }
    let staging = beside(upload_dir, "restoring");
    let _ = std::fs::remove_dir_all(&staging);
    let files = match stage_uploads(&staging, &pkg) {
        Ok(files) => files,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(e);
        }
    };
    workforce::snapshot(db, "before restoring a database package").await?;
    let (report, added, renamed) = match restore_rows(db, &pkg, n).await {
        Ok(done) => done,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(match e {
                AppError::Db(e) if refused_record(&e) => {
                    tracing::warn!(error = %e, "a package's records were refused");
                    AppError::bad("This package holds records this installation refuses, so nothing was restored.")
                }
                other => other,
            });
        }
    };
    swap_in(upload_dir, &staging).map_err(|e| AppError::Internal(anyhow::anyhow!("records restored, but the uploaded files were not swapped in: {e}")))?;
    Ok(Restored { tables: report, accounts_added: added, accounts_renamed: renamed, workers, files })
}

/// A record the database refuses (SQLSTATE class 22, a value it cannot read,
/// or 23, a broken rule such as a CHECK): the package's fault, not the server's.
fn refused_record(e: &sea_orm::DbErr) -> bool {
    use sea_orm::{sqlx, DbErr, RuntimeErr};
    match e {
        DbErr::Exec(RuntimeErr::SqlxError(sqlx::Error::Database(d))) | DbErr::Query(RuntimeErr::SqlxError(sqlx::Error::Database(d))) => {
            d.code().is_some_and(|c| c.starts_with("22") || c.starts_with("23"))
        }
        _ => false,
    }
}

/// The folder the safety copies and daily packages go in: `<data>/backups`.
pub fn backups_dir(upload_dir: &Path) -> PathBuf {
    upload_dir.parent().unwrap_or(Path::new(".")).join("backups")
}

/// Clear data, Load sample data and a restore in production, and the daily job,
/// save the whole installation as `<data>/backups/<label>-<time>.smpkg`: a
/// package whose passphrase is this installation's personnel key (64 hex
/// characters). Restore it through Settings → Backup with that key as the passphrase.
pub async fn safety_copy(db: &DatabaseConnection, upload_dir: &Path, label: &str) -> AppResult<PathBuf> {
    let passphrase = crate::services::vault::key_hex()
        .ok_or_else(|| AppError::bad("Nothing was changed: this installation has no personnel data key loaded, so no safety copy could be made."))?;
    write_copy(db, upload_dir, &backups_dir(upload_dir), label, passphrase).await
}

/// The daily package (D-104): a safety copy labelled `daily`.
pub async fn daily_copy(db: &DatabaseConnection, upload_dir: &Path) -> AppResult<PathBuf> {
    safety_copy(db, upload_dir, "daily").await
}

/// `<label>-YYYYMMDD-HHMMSS.smpkg` taken apart (the time is UTC, as written).
fn parse_name(name: &str) -> Option<(&str, chrono::DateTime<Utc>)> {
    let mut parts = name.strip_suffix(".smpkg")?.rsplitn(3, '-');
    let (time, date, label) = (parts.next()?, parts.next()?, parts.next()?);
    if time.len() != 6 || date.len() != 8 || !(time.bytes().chain(date.bytes())).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let at = chrono::NaiveDateTime::parse_from_str(&format!("{date}{time}"), "%Y%m%d%H%M%S").ok()?;
    Some((label, at.and_utc()))
}

/// Every package in `dir` as (label, taken at, bytes): regular files only, newest first.
fn list_packages(dir: &Path) -> std::io::Result<Vec<(String, chrono::DateTime<Utc>, u64)>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let Ok(meta) = std::fs::symlink_metadata(e.path()) else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        if let (true, Some((label, at))) = (meta.is_file(), parse_name(&name)) {
            out.push((label.to_string(), at, meta.len()));
        }
    }
    out.sort_by(|a, b| b.1.cmp(&a.1));
    Ok(out)
}

/// The newest package of each of the labels the app writes. Unreadable folder: none (logged, never shown).
pub fn latest_packages(upload_dir: &Path) -> Vec<shared::api::BackupFile> {
    let all = match list_packages(&backups_dir(upload_dir)) {
        Ok(all) => all,
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(error = %e, "the backups folder could not be read");
            }
            return vec![];
        }
    };
    ["daily", "before-restore", "before-clear-data", "before-sample-data"]
        .iter()
        .filter_map(|l| all.iter().find(|p| p.0 == *l))
        .map(|(label, taken_at, bytes)| shared::api::BackupFile { label: label.clone(), taken_at: *taken_at, bytes: *bytes })
        .collect()
}

/// When the newest `daily` package was taken, if there is one.
pub fn last_daily(upload_dir: &Path) -> Option<chrono::DateTime<Utc>> {
    list_packages(&backups_dir(upload_dir)).ok()?.into_iter().find(|p| p.0 == "daily").map(|p| p.1)
}

/// Deletes the oldest `daily-YYYYMMDD-HHMMSS.smpkg` files past `keep`. Only exact
/// matches that are regular files: the owner's dumps, `before-*` copies, `.part`
/// files and checkpoint folders sharing the folder are never touched.
pub fn prune_daily(dir: &Path, keep: usize) -> std::io::Result<usize> {
    let mut names: Vec<String> = list_packages(dir)?.into_iter().filter(|p| p.0 == "daily").map(|p| format!("daily-{}.smpkg", p.1.format("%Y%m%d-%H%M%S"))).collect();
    names.sort_unstable_by(|a, b| b.cmp(a));
    let mut gone = 0;
    for name in names.into_iter().skip(keep) {
        std::fs::remove_file(dir.join(name))?;
        gone += 1;
    }
    Ok(gone)
}

/// (free, total) bytes of the disk holding the data folder, on Unix.
pub fn disk_space(upload_dir: &Path) -> (Option<u64>, Option<u64>) {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let dir = upload_dir.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return (None, None) };
        let mut st = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
        // SAFETY: `path` is NUL-terminated and `st` is a valid out-pointer; it is read only when the call returns 0.
        if unsafe { libc::statvfs(path.as_ptr(), st.as_mut_ptr()) } != 0 {
            return (None, None);
        }
        let st = unsafe { st.assume_init() };
        let unit = st.f_frsize as u64;
        (Some(st.f_bavail as u64 * unit), Some(st.f_blocks as u64 * unit))
    }
    #[cfg(not(unix))]
    {
        let _ = upload_dir;
        // shortcut: free space is measured on Unix only (the NAS); add a Windows call if production ever runs there.
        (None, None)
    }
}

async fn write_copy(db: &DatabaseConnection, upload_dir: &Path, dir: &Path, label: &str, passphrase: String) -> AppResult<PathBuf> {
    let refused = |e: String| AppError::bad(format!("Nothing was changed: the safety copy could not be saved in {} ({e}).", dir.display()));
    std::fs::create_dir_all(dir).map_err(|e| refused(e.to_string()))?;
    let pkg = build(db, upload_dir).await?;
    let sealed = tokio::task::spawn_blocking(move || workforce::encrypt_agwcz(&pkg, &passphrase)).await.map_err(|e| refused(e.to_string()))??;
    let file = dir.join(format!("{label}-{}.smpkg", Utc::now().format("%Y%m%d-%H%M%S")));
    // Written aside first, so a half-written file never looks like a backup.
    let part = file.with_extension("smpkg.part");
    let written = serde_json::to_vec(&sealed).map_err(|e| e.to_string()).and_then(|bytes| save_synced(dir, &part, &file, &bytes).map_err(|e| e.to_string()));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&part);
        return Err(refused(e));
    }
    Ok(file)
}

/// The reset the copy guards commits straight after (and PostgreSQL flushes that),
/// so the copy and its name are flushed to disk first.
fn save_synced(dir: &Path, part: &Path, file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::fs::File::create(part)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    std::fs::rename(part, file)?;
    // The rename lasts once the folder is flushed (Windows can't open a folder to flush it).
    #[cfg(unix)]
    std::fs::File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

/// A folder next to the upload folder (same disk, so moving files is a rename).
fn beside(upload_dir: &Path, suffix: &str) -> PathBuf {
    let name = upload_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "uploads".into());
    upload_dir.with_file_name(format!("{name}.{suffix}"))
}

/// Decodes and writes the package's files into `staging`; returns how many.
pub(super) fn stage_uploads(staging: &Path, pkg: &Value) -> AppResult<usize> {
    let io = |e: std::io::Error| AppError::bad(format!("Could not write the package's files: {e}"));
    std::fs::create_dir_all(staging).map_err(io)?;
    let mut files = 0;
    for (rel, data) in pkg["uploads"].as_object().into_iter().flatten() {
        let Some(path) = safe_path(staging, rel) else { continue };
        let bytes = B64.decode(data.as_str().unwrap_or("")).map_err(|_| AppError::bad("The package has a damaged file."))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        std::fs::write(&path, bytes).map_err(io)?;
        files += 1;
    }
    Ok(files)
}

/// Replaces the upload folder's contents with the staged ones: the current
/// files go aside into `<uploads>.previous`, deleted only once every staged
/// file is in. A failure names the folders, so the files can be put back by
/// hand; a `.previous` that still holds files is never overwritten.
fn swap_in(upload_dir: &Path, staging: &Path) -> Result<(), String> {
    let previous = beside(upload_dir, "previous");
    let _ = std::fs::remove_dir(&previous); // only when empty
    std::fs::create_dir(&previous).map_err(|e| format!("could not make {} ({e}); {} is unchanged", previous.display(), upload_dir.display()))?;
    std::fs::create_dir_all(upload_dir).map_err(|e| format!("could not make {}: {e}", upload_dir.display()))?;
    let moving = |from: &Path, to: &Path| -> Result<(), String> {
        let entries = std::fs::read_dir(from).map_err(|e| format!("could not read {}: {e}", from.display()))?;
        for entry in entries {
            let p = entry.map_err(|e| format!("could not read {}: {e}", from.display()))?.path();
            std::fs::rename(&p, to.join(p.file_name().unwrap_or_default())).map_err(|e| format!("could not move {} into {}: {e}", p.display(), to.display()))?;
        }
        Ok(())
    };
    moving(upload_dir, &previous).map_err(|e| format!("{e}; the files moved so far are in {}, the rest still in {}", previous.display(), upload_dir.display()))?;
    moving(staging, upload_dir).map_err(|e| {
        format!("{e}; the old files are in {}, the new ones partly in {} and partly still in {}", previous.display(), upload_dir.display(), staging.display())
    })?;
    let _ = std::fs::remove_dir_all(&previous);
    let _ = std::fs::remove_dir_all(staging);
    Ok(())
}

/// Puts one table's package rows back (the table is already empty).
pub(super) async fn put_back<C: ConnectionTrait>(db: &C, t: &str, rows: &[Value]) -> AppResult<()> {
    let columns = db
        .query_all(stmt(
            "SELECT column_name::text AS c FROM information_schema.columns WHERE table_schema = current_schema() AND table_name = $1 ORDER BY ordinal_position",
            vec![t.into()],
        ))
        .await?
        .iter()
        .map(|r| r.try_get::<String>("", "c"))
        .collect::<Result<Vec<_>, _>>()?;
    db.execute(stmt(&insert_rows_sql(t, &columns, rows), vec![Value::Array(rows.to_vec()).into()])).await?;
    if columns.iter().any(|c| c == "seq") {
        // An identity column carries on after the restored rows, so rows written later sort after them.
        db.execute_unprepared(&format!("SELECT setval(pg_get_serial_sequence('{t}', 'seq'), (SELECT max(seq) FROM {t}))")).await?;
    }
    Ok(())
}

/// The records: accounts, estate, settings and workforce, in one transaction.
async fn restore_rows(db: &DatabaseConnection, pkg: &Value, n: workforce::Normalized) -> AppResult<(Vec<(String, usize)>, usize, usize)> {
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
    let tables = crate::tables::package();
    txn.execute_unprepared(&format!("TRUNCATE {}", tables.iter().rev().cloned().collect::<Vec<_>>().join(", "))).await?;
    let mut report = vec![];
    for t in &tables {
        let rows = pkg["tables"][*t].as_array().cloned().unwrap_or_default();
        if !rows.is_empty() {
            put_back(&txn, t, &rows).await?;
        }
        report.push((t.to_string(), rows.len()));
    }
    if let Some(s) = pkg["tables"]["estate_settings"].as_array().and_then(|a| a.first()) {
        txn.execute_unprepared("DELETE FROM estate_settings").await?;
        txn.execute(stmt("INSERT INTO estate_settings SELECT * FROM jsonb_populate_record(NULL::estate_settings, $1)", vec![s.clone().into()])).await?;
    }
    crate::services::domains::reconcile(&txn).await?;
    crate::routes::maint::classification::reconcile(&txn).await?;
    // A package from before construction progress carries phases but no milestones (migration 36).
    crate::services::construction::sync_all(&txn).await?;
    // The workforce, through the usual importer (stored encrypted), in the same transaction.
    txn.execute_unprepared("DELETE FROM workforce_records; DELETE FROM workers").await?;
    workforce::import(&txn, n, shared::api::ImportMode::Merge, true, &serde_json::Map::new()).await?;
    txn.commit().await?;
    Ok((report, added, renamed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_earlier_schema_since_usernames_still_restores() {
        use sea_orm_migration::MigratorTrait;
        let names: Vec<String> = crate::migrations::Migrator::migrations().iter().map(|m| m.name().to_string()).collect();
        let from = names.iter().position(|n| n == "m20261120_000009_username").unwrap();
        for older in &names[from..names.len() - 1] {
            assert!(RESTORABLE_OLDER.contains(&older.as_str()), "{older}: can a package made at this schema be restored? List it in RESTORABLE_OLDER");
        }
        // Listed ahead of the next migration, so these packages keep restoring after it.
        for wanted in ["m20261215_000024_roles_worker_link", "m20261216_000025_profile_requests", "m20261217_000026_job_order_status"] {
            assert!(RESTORABLE_OLDER.contains(&wanted), "{wanted}");
        }
        for listed in RESTORABLE_OLDER {
            assert!(names.iter().any(|n| n == listed), "{listed} is not a migration");
        }
    }

    fn scratch() -> PathBuf {
        std::env::temp_dir().join(format!("sm-package-{}", Uuid::new_v4()))
    }

    #[test]
    fn swap_in_replaces_the_files_and_tidies_up() {
        let base = scratch();
        let (uploads, staging) = (base.join("uploads"), base.join("uploads.restoring"));
        for (dir, file) in [(&uploads, "photos/old.jpg"), (&staging, "photos/new.jpg")] {
            std::fs::create_dir_all(dir.join("photos")).unwrap();
            std::fs::write(dir.join(file), file).unwrap();
        }
        swap_in(&uploads, &staging).unwrap();
        assert!(uploads.join("photos/new.jpg").exists() && !uploads.join("photos/old.jpg").exists());
        assert!(!staging.exists() && !base.join("uploads.previous").exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn swap_in_never_overwrites_files_left_aside() {
        let base = scratch();
        let (uploads, staging, previous) = (base.join("uploads"), base.join("uploads.restoring"), base.join("uploads.previous"));
        for (dir, file) in [(&uploads, "a.jpg"), (&staging, "b.jpg"), (&previous, "only-copy.jpg")] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(file), file).unwrap();
        }
        let err = swap_in(&uploads, &staging).unwrap_err();
        assert!(err.contains("uploads.previous") && err.contains("unchanged"), "{err}");
        assert!(previous.join("only-copy.jpg").exists() && uploads.join("a.jpg").exists() && staging.join("b.jpg").exists());
        // An empty one left behind is no obstacle.
        std::fs::remove_file(previous.join("only-copy.jpg")).unwrap();
        swap_in(&uploads, &staging).unwrap();
        assert!(uploads.join("b.jpg").exists() && !uploads.join("a.jpg").exists() && !previous.exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn pruning_touches_only_exact_daily_packages_and_keeps_the_newest() {
        let dir = scratch();
        std::fs::create_dir_all(&dir).unwrap();
        let daily: Vec<String> = (1..=16).map(|d| format!("daily-202611{d:02}-013000.smpkg")).collect();
        for n in &daily {
            std::fs::write(dir.join(n), b"x").unwrap();
        }
        let others = ["daily-foo.smpkg", "daily-20261201-010000.smpkg.part", "before-clear-data-20261201-010000.smpkg", "x.dump"];
        for n in others {
            std::fs::write(dir.join(n), b"x").unwrap();
        }
        std::fs::create_dir(dir.join("close-phase16-20261207-2248")).unwrap();
        assert_eq!(prune_daily(&dir, 14).unwrap(), 2);
        assert!(!dir.join(&daily[0]).exists() && !dir.join(&daily[1]).exists());
        assert!(daily[2..].iter().all(|n| dir.join(n).exists()));
        assert!(others.iter().all(|n| dir.join(n).exists()) && dir.join("close-phase16-20261207-2248").is_dir());
        assert_eq!(prune_daily(&dir, 14).unwrap(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_latest_package_of_each_label_is_listed_without_paths() {
        let base = scratch();
        let backups = base.join("backups");
        std::fs::create_dir_all(&backups).unwrap();
        for n in ["daily-20261201-013000.smpkg", "daily-20261202-013000.smpkg", "before-restore-20261130-101010.smpkg", "other-20261201-013000.smpkg", "daily-foo.smpkg"] {
            std::fs::write(backups.join(n), b"abc").unwrap();
        }
        let got = latest_packages(&base.join("uploads"));
        let labels: Vec<_> = got.iter().map(|f| f.label.as_str()).collect();
        assert_eq!(labels, ["daily", "before-restore"]);
        assert_eq!(got[0].taken_at.to_rfc3339(), "2026-12-02T01:30:00+00:00");
        assert_eq!(got[0].bytes, 3);
        assert_eq!(last_daily(&base.join("uploads")), Some(got[0].taken_at));
        assert!(latest_packages(&base.join("missing").join("uploads")).is_empty());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[tokio::test]
    async fn a_safety_copy_that_cannot_be_saved_refuses() {
        let base = scratch();
        std::fs::create_dir_all(&base).unwrap();
        // A file where the data folder should be: the backups folder cannot be made.
        let data = base.join("data");
        std::fs::write(&data, b"not a folder").unwrap();
        let err = write_copy(&DatabaseConnection::default(), &data.join("uploads"), &data.join("backups"), "before-clear-data", "k".repeat(64)).await.unwrap_err();
        assert!(matches!(&err, AppError::BadRequest(m) if m.starts_with("Nothing was changed")), "{err}");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_safety_copy_is_flushed_then_renamed_into_place() {
        let base = scratch();
        std::fs::create_dir_all(&base).unwrap();
        let (part, file) = (base.join("copy.smpkg.part"), base.join("copy.smpkg"));
        save_synced(&base, &part, &file, b"sealed").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"sealed");
        assert!(!part.exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[tokio::test]
    async fn a_safety_copy_opens_with_its_passphrase() {
        let Some(db) = crate::testdb::connect().await else { return };
        let base = scratch();
        let file = write_copy(&db, &base.join("uploads"), &base.join("backups"), "before-clear-data", "k".repeat(64)).await.unwrap();
        assert!(file.file_name().unwrap().to_string_lossy().starts_with("before-clear-data-"), "{}", file.display());
        let env: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(workforce::decrypt_agwcz(&env, &"k".repeat(64)).unwrap()["format"], FORMAT);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[tokio::test]
    async fn refused_records_are_told_apart() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let e = txn
            .execute_unprepared("INSERT INTO job_order_requests (id, batch, requested_by, status) VALUES (gen_random_uuid(), '{}'::jsonb, gen_random_uuid(), 'NotAVariant')")
            .await
            .unwrap_err();
        txn.rollback().await.unwrap();
        assert!(refused_record(&e), "{e}");
        assert!(!refused_record(&sea_orm::DbErr::Custom("connection lost".into())));
    }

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
