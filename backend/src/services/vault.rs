//! Encryption at rest for personnel data (workers, every workforce list
//! including the clinic, workforce snapshots, profile change requests and the
//! write replies kept for repeats): AES-256-GCM with a random 96-bit nonce per
//! value. Login accounts are not personnel data and are not touched here.
//!
//! The key comes from `SITEMONITOR_DATA_KEY` (64 hex characters) or, failing
//! that, `data/keys/personnel.key`, which is created on first start. Without
//! the key the personnel data cannot be read, so keep a copy of it somewhere
//! safe (not in Git). Moving data between machines goes through encrypted
//! backup packages with their own passphrase, so the key never has to travel.

use std::path::Path;
use std::sync::OnceLock;

use aes_gcm::aead::{Aead, OsRng};
use aes_gcm::{AeadCore, Aes256Gcm, Key, KeyInit, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{json, Map, Value};

use crate::error::{AppError, AppResult};

const PREFIX: &str = "smv1:";
static KEY: OnceLock<Key<Aes256Gcm>> = OnceLock::new();

fn parse_hex(text: &str) -> Option<Key<Aes256Gcm>> {
    let t = text.trim();
    if t.len() != 64 {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..64).step_by(2).map(|i| u8::from_str_radix(&t[i..i + 2], 16).ok()).collect();
    Some(*Key::<Aes256Gcm>::from_slice(&bytes?))
}

/// Loads (or on first start creates) the personnel data key.
pub fn init(key_file: &Path) -> anyhow::Result<()> {
    load(key_file, true)
}

/// What `serve` and `parity-check` use: like `init`, but a key is never made
/// silently for a database that already holds accounts (D-100). A missing key
/// there means the key file was lost or not mounted, and a new key would make
/// every sealed value and every backup unreadable.
pub async fn init_checked(db: &impl ConnectionTrait, key_file: &Path) -> anyhow::Result<()> {
    check_key_allowed(db, key_file).await?;
    init(key_file)
}

async fn check_key_allowed(db: &impl ConnectionTrait, key_file: &Path) -> anyhow::Result<()> {
    let env_set = std::env::var("SITEMONITOR_DATA_KEY").is_ok_and(|v| !v.trim().is_empty());
    let file_exists = key_file.exists();
    // Only asked when it matters: with a key in place the database is not read at all.
    let has_accounts = if env_set || file_exists { false } else { has_accounts(db).await? };
    anyhow::ensure!(
        may_create_key(env_set, file_exists, has_accounts),
        "The personnel data key {} is missing, and this database already holds accounts and sealed data. Restore the key file from your backup, or set SITEMONITOR_DATA_KEY. Starting with a new key would make every sealed value and every backup unreadable. If the key is truly lost, `backend new-key` creates a new one.",
        key_file.display()
    );
    Ok(())
}

/// Whether start-up may go on to `init`: a key is supplied, or there is nothing yet that a new one could lock away.
fn may_create_key(env_set: bool, file_exists: bool, has_accounts: bool) -> bool {
    env_set || file_exists || !has_accounts
}

async fn has_accounts(db: &impl ConnectionTrait) -> anyhow::Result<bool> {
    let row = db.query_one(sql("SELECT EXISTS (SELECT 1 FROM users) AS e")).await?;
    Ok(row.map(|r| r.try_get::<bool>("", "e")).transpose()?.unwrap_or(false))
}

/// `backend new-key`: the deliberate way to start over with a new key when the old one is truly lost.
/// Refuses while a key file exists or `SITEMONITOR_DATA_KEY` is set.
pub fn new_key(key_file: &Path) -> anyhow::Result<()> {
    anyhow::ensure!(!std::env::var("SITEMONITOR_DATA_KEY").is_ok_and(|v| !v.trim().is_empty()), "refused: SITEMONITOR_DATA_KEY is set, so there is already a key.");
    anyhow::ensure!(!key_file.exists(), "refused: {} already exists. Move it away yourself first if you really mean to replace it.", key_file.display());
    load(key_file, true)
}

/// Loads the personnel data key and never creates one (`backend verify-key`
/// checks the key a restore brought along, so a missing key is an error).
pub fn load_existing(key_file: &Path) -> anyhow::Result<()> {
    load(key_file, false)
}

fn load(key_file: &Path, create: bool) -> anyhow::Result<()> {
    let key = match std::env::var("SITEMONITOR_DATA_KEY") {
        Ok(v) if !v.trim().is_empty() => parse_hex(&v).ok_or_else(|| anyhow::anyhow!("SITEMONITOR_DATA_KEY must be 64 hex characters (32 bytes)"))?,
        _ => match std::fs::read_to_string(key_file) {
            Ok(text) => parse_hex(&text).ok_or_else(|| anyhow::anyhow!("{} is not a valid key (64 hex characters)", key_file.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !create => {
                anyhow::bail!("no personnel data key: {} does not exist and SITEMONITOR_DATA_KEY is not set", key_file.display())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let key = Aes256Gcm::generate_key(OsRng);
                if let Some(dir) = key_file.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
                std::fs::write(key_file, hex + "\n")?;
                tracing::warn!(file = %key_file.display(), "created a new personnel data key: back it up somewhere safe (not in Git)");
                key
            }
            Err(e) => return Err(e.into()),
        },
    };
    let _ = KEY.set(key);
    Ok(())
}

fn cipher() -> AppResult<Aes256Gcm> {
    // Tests and one-off commands that never called `init` get a throwaway key
    // (kept apart, so `key_hex` never hands it out).
    static THROWAWAY: OnceLock<Key<Aes256Gcm>> = OnceLock::new();
    let key = KEY.get().unwrap_or_else(|| THROWAWAY.get_or_init(throwaway_key));
    Ok(Aes256Gcm::new(key))
}

/// A fresh key, or for the database tests the scratch database's own key
/// (`SITEMONITOR_TEST_DATA_KEY_FILE`, usually `data/e2e/keys/personnel.key`), so
/// the personnel data the e2e server sealed there opens. Chosen once, before any use.
fn throwaway_key() -> Key<Aes256Gcm> {
    #[cfg(test)]
    if let Ok(file) = std::env::var("SITEMONITOR_TEST_DATA_KEY_FILE") {
        let text = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("SITEMONITOR_TEST_DATA_KEY_FILE ({file}): {e}"));
        return parse_hex(&text).unwrap_or_else(|| panic!("SITEMONITOR_TEST_DATA_KEY_FILE ({file}) is not a key (64 hex characters)"));
    }
    Aes256Gcm::generate_key(OsRng)
}

/// This installation's key as 64 hex characters, once `init` loaded it.
pub fn key_hex() -> Option<String> {
    KEY.get().map(|key| key.iter().map(|b| format!("{b:02x}")).collect())
}

/// Whether stored text is sealed (not whether this key opens it).
pub fn is_sealed(text: &str) -> bool {
    text.starts_with(PREFIX)
}

/// Sealed Residential columns (`res_*`, Phase 09): JSONB holding `seal` output, NULL when the source had no value.
pub const RES_SEALED: &[(&str, &str)] = &[
    ("res_raw_records", "raw_sealed"),
    ("res_rooms", "label_sealed"),
    ("res_room_aliases", "alias_sealed"),
    ("res_people", "name_sealed"),
    ("res_equipment", "room_raw_sealed"),
    ("res_equipment", "installed_by_sealed"),
    ("res_equipment", "notes_sealed"),
    ("res_work_orders", "notes_sealed"),
    ("res_work_orders", "technician_names_sealed"),
    ("res_work_order_rooms", "room_raw_sealed"),
    ("res_access_requests", "requested_guard_sealed"),
    ("res_access_requests", "responder_sealed"),
    ("res_access_requests", "notes_sealed"),
    ("res_planned_tasks", "notes_sealed"),
    ("res_planned_tasks", "technician_names_sealed"),
    ("res_planned_task_rooms", "room_raw_sealed"),
    ("res_replacement_requests", "reason_sealed"),
    ("res_replacement_requests", "submitted_by_sealed"),
    ("res_replacement_requests", "responded_by_sealed"),
    ("res_replacement_requests", "response_notes_sealed"),
    ("res_replacement_requests", "forwarded_by_sealed"),
    // Phase 11: work, monitoring, findings, alerts.
    ("res_work_orders", "reporter_sealed"),
    ("res_work_orders", "blocked_reason_sealed"),
    ("res_work_orders", "deferred_reason_sealed"),
    ("res_plan_matches", "decision_reason_sealed"),
    ("res_monitoring_observations", "reporter_sealed"),
    ("res_monitoring_observations", "note_sealed"),
    ("res_findings", "description_sealed"),
    ("res_findings", "resolution_sealed"),
    ("res_alerts", "resolution_sealed"),
    ("res_alert_events", "note_sealed"),
    // Phase 12A: equipment, access permissions, replacements.
    ("res_equipment", "retired_reason_sealed"),
    ("res_asset_events", "note_sealed"),
    ("res_access_requests", "revoked_reason_sealed"),
    ("res_replacement_requests", "cancelled_reason_sealed"),
    ("res_replacement_followups", "note_sealed"),
];

/// Sealed Financial columns (`bmp_*`, Phase 13A, O-08 proposal): free text that may name people
/// (a client, an income source, notes, reasons, audit summaries and diffs) and the raw archive.
/// Supplier, item names, categories, amounts and dates stay plain: search, duplicate detection and reports need them.
pub const BMP_SEALED: &[(&str, &str)] = &[
    ("bmp_raw_records", "raw_sealed"),
    ("bmp_review_items", "reason_sealed"),
    ("bmp_projects", "client_sealed"),
    ("bmp_projects", "audited_by_sealed"),
    ("bmp_projects", "return_ref_sealed"),
    ("bmp_projects", "closeout_notes_sealed"),
    ("bmp_incomes", "source_sealed"),
    ("bmp_incomes", "notes_sealed"),
    ("bmp_audit_events", "summary_sealed"),
    ("bmp_audit_events", "diff_sealed"),
    ("bmp_audit_events", "before_sealed"),
    ("bmp_audit_events", "after_sealed"),
    ("bmp_audit_events", "reason_sealed"),
];

/// Sealed Infraction columns (`idm_*`, Phase 22): everything a person wrote about people (descriptions, remarks,
/// reasons, the transcribed statements, the audit summaries) and the copy of a tagged person's name and A-number.
pub const IDM_SEALED: &[(&str, &str)] = &[
    ("idm_cases", "description_sealed"),
    ("idm_cases", "remarks_sealed"),
    ("idm_case_people", "person_sealed"),
    ("idm_case_people", "removed_reason_sealed"),
    ("idm_findings", "reason_sealed"),
    ("idm_actions", "reason_sealed"),
    ("idm_actions", "step_reason_sealed"),
    ("idm_transcription_revisions", "text_sealed"),
    ("idm_attachments", "removed_reason_sealed"),
    ("idm_audit_events", "summary_sealed"),
    ("idm_audit_events", "reason_sealed"),
];

/// (opened, failed, plain) over stored values: `failed` were sealed with
/// another key or are damaged; `plain` were never sealed.
pub fn tally(values: impl IntoIterator<Item = Value>) -> [usize; 3] {
    let mut n = [0; 3];
    for v in values {
        let sealed = v.as_str().is_some_and(is_sealed);
        n[if !sealed { 2 } else if open(v).is_ok() { 0 } else { 1 }] += 1;
    }
    n
}

fn sql(text: &str) -> Statement {
    Statement::from_string(DbBackend::Postgres, text)
}

/// Personnel data outside the workforce tables that reads without the key
/// (`backend audit-data`; the `_plain` counts should be 0). Kept replies with
/// an empty body carry nothing and are not counted.
pub async fn plain_counts(db: &impl ConnectionTrait) -> AppResult<Map<String, Value>> {
    const COUNTS: [(&str, &str); 4] = [
        ("profile_requests", "SELECT COUNT(*) AS n FROM profile_change_requests"),
        (
            "profile_requests_plain",
            "SELECT COUNT(*) AS n FROM profile_change_requests WHERE NOT (jsonb_typeof(data) = 'string' AND data #>> '{}' LIKE 'smv1:%')",
        ),
        ("replies", "SELECT COUNT(*) AS n FROM idempotency_keys WHERE length(body) > 0"),
        ("replies_plain", "SELECT COUNT(*) AS n FROM idempotency_keys WHERE length(body) > 0 AND substring(body FROM 1 FOR 5) <> 'smv1:'::bytea"),
    ];
    let mut out = Map::new();
    for (name, query) in COUNTS {
        let n: i64 = match db.query_one(sql(query)).await? {
            Some(row) => row.try_get("", "n")?,
            None => 0,
        };
        out.insert(name.into(), n.into());
    }
    // Residential and Financial: every non-null `*_sealed` value, and those that are not sealed text.
    for (name, columns) in [("residential", RES_SEALED), ("financial", BMP_SEALED), ("infractions", IDM_SEALED)] {
        let (mut total, mut plain) = (0i64, 0i64);
        for (table, column) in columns {
            let query = format!(
                "SELECT COUNT({column}) AS n, COUNT(*) FILTER (WHERE {column} IS NOT NULL AND NOT (jsonb_typeof({column}) = 'string' AND {column} #>> '{{}}' LIKE 'smv1:%')) AS p FROM {table}"
            );
            if let Some(row) = db.query_one(sql(&query)).await? {
                total += row.try_get::<i64>("", "n")?;
                plain += row.try_get::<i64>("", "p")?;
            }
        }
        out.insert(format!("{name}_sealed"), total.into());
        out.insert(format!("{name}_sealed_plain"), plain.into());
    }
    Ok(out)
}

/// Opens every sealed value with the loaded key (`backend verify-key`): per
/// column, how many opened, failed and were plain. Counts only, never values;
/// a table this database does not have yet is left out.
pub async fn verify(db: &impl ConnectionTrait) -> AppResult<Map<String, Value>> {
    const COLUMNS: [(&str, &str, &str); 3] = [
        ("workers.profile", "workers", "SELECT profile AS v FROM workers"),
        ("profile_change_requests.data", "profile_change_requests", "SELECT data AS v FROM profile_change_requests"),
        // Kept replies are bytes holding the sealed text ('escape' never fails on other bytes).
        ("idempotency_keys.body", "idempotency_keys", "SELECT to_jsonb(encode(body, 'escape')) AS v FROM idempotency_keys WHERE length(body) > 0"),
    ];
    let mut out = Map::new();
    let residential: Vec<(String, &str, String)> = RES_SEALED
        .iter()
        .chain(BMP_SEALED)
        .chain(IDM_SEALED)
        .map(|(t, c)| (format!("{t}.{c}"), *t, format!("SELECT {c} AS v FROM {t} WHERE {c} IS NOT NULL")))
        .collect();
    let all = COLUMNS.iter().map(|(n, t, q)| (n.to_string(), *t, q.to_string())).chain(residential);
    for (name, table, query) in all {
        let exists = db.query_one(sql(&format!("SELECT to_regclass('{table}') IS NOT NULL AS ok"))).await?;
        if !exists.map(|r| r.try_get::<bool>("", "ok")).transpose()?.unwrap_or(false) {
            continue;
        }
        let rows = db.query_all(sql(&query)).await?;
        let values = rows.iter().map(|r| r.try_get::<Value>("", "v")).collect::<Result<Vec<_>, _>>()?;
        let [opened, failed, plain] = tally(values);
        out.insert(name, json!({ "opened": opened, "failed": failed, "plain": plain }));
    }
    Ok(out)
}

/// Encrypts a JSON value into a JSON string: `"smv1:" + base64(nonce ‖ ciphertext ‖ tag)`.
pub fn seal(v: &Value) -> AppResult<Value> {
    let plain = serde_json::to_vec(v).map_err(|e| AppError::bad(e.to_string()))?;
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let ct = cipher()?.encrypt(&nonce, plain.as_ref()).map_err(|_| AppError::bad("Could not encrypt personnel data."))?;
    let mut out = nonce.to_vec();
    out.extend(ct);
    Ok(Value::String(format!("{PREFIX}{}", B64.encode(out))))
}

/// Decrypts a sealed value; anything not sealed (data from before encryption) is returned as is.
pub fn open(v: Value) -> AppResult<Value> {
    let Some(text) = v.as_str().and_then(|s| s.strip_prefix(PREFIX)) else { return Ok(v) };
    let raw = B64.decode(text).map_err(|_| AppError::bad("Stored personnel data is damaged."))?;
    if raw.len() < 12 + 16 {
        return Err(AppError::bad("Stored personnel data is damaged."));
    }
    let (nonce, ct) = raw.split_at(12);
    let plain = cipher()?
        .decrypt(Nonce::from_slice(nonce), ct)
        .map_err(|_| AppError::bad("Personnel data could not be decrypted: this server has a different data key (data/keys/personnel.key or SITEMONITOR_DATA_KEY)."))?;
    serde_json::from_slice(&plain).map_err(|_| AppError::bad("Stored personnel data is damaged."))
}

/// Marks a file sealed by `seal_bytes`.
const FILE_PREFIX: &[u8] = b"smvf1 ";

/// Encrypts a file with the personnel key: `"smvf1 " + nonce + ciphertext + tag`.
pub fn seal_bytes(plain: &[u8]) -> AppResult<Vec<u8>> {
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let ct = cipher()?.encrypt(&nonce, plain).map_err(|_| AppError::bad("Could not encrypt the file."))?;
    let mut out = FILE_PREFIX.to_vec();
    out.extend_from_slice(&nonce);
    out.extend(ct);
    Ok(out)
}

/// Decrypts a file sealed by `seal_bytes`; a file without the marker (stored before encryption) is returned as is.
pub fn open_bytes(raw: Vec<u8>) -> AppResult<Vec<u8>> {
    let Some(rest) = raw.strip_prefix(FILE_PREFIX) else { return Ok(raw) };
    if rest.len() < 12 + 16 {
        return Err(AppError::bad("The stored file is damaged."));
    }
    let (nonce, ct) = rest.split_at(12);
    cipher()?
        .decrypt(Nonce::from_slice(nonce), ct)
        .map_err(|_| AppError::bad("The file could not be decrypted: this server has a different data key (data/keys/personnel.key or SITEMONITOR_DATA_KEY)."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn files_seal_open_refuse_tampering_and_pass_old_files_through() {
        let pdf = b"%PDF-1.7 a handwritten statement".to_vec();
        let sealed = seal_bytes(&pdf).unwrap();
        assert!(sealed.starts_with(FILE_PREFIX) && !sealed.windows(4).any(|w| w == b"%PDF"), "nothing readable on disk");
        assert_ne!(seal_bytes(&pdf).unwrap(), sealed, "a fresh nonce each time");
        assert_eq!(open_bytes(sealed.clone()).unwrap(), pdf);
        let mut bad = sealed;
        *bad.last_mut().unwrap() ^= 1;
        assert!(open_bytes(bad).is_err(), "a changed byte is refused");
        assert_eq!(open_bytes(pdf.clone()).unwrap(), pdf, "a file stored before encryption opens as it is");
    }

    #[test]
    fn round_trip_unique_nonces_tamper_and_plain_passthrough() {
        let v = json!({ "name": "Test Person", "medical": "none" });
        let a = seal(&v).unwrap();
        let b = seal(&v).unwrap();
        assert!(a.as_str().unwrap().starts_with(PREFIX));
        assert_ne!(a, b, "a fresh nonce every time");
        assert!(!a.as_str().unwrap().contains("Test Person"));
        assert_eq!(open(a.clone()).unwrap(), v);
        // Any change to the stored text is caught by the GCM tag.
        let mut s = a.as_str().unwrap().to_string();
        let last = s.pop().unwrap();
        s.push(if last == 'A' { 'B' } else { 'A' });
        assert!(open(Value::String(s)).is_err());
        // Data stored before encryption still reads.
        assert_eq!(open(json!({ "x": 1 })).unwrap(), json!({ "x": 1 }));
    }

    #[test]
    fn hex_keys() {
        assert!(parse_hex(&"ab".repeat(32)).is_some());
        assert!(parse_hex("abc").is_none());
        assert!(parse_hex(&"zz".repeat(32)).is_none());
    }

    #[test]
    fn tally_counts_opened_failed_and_plain() {
        let sealed = seal(&json!({ "name": "Test Person" })).unwrap();
        let mut tampered = sealed.as_str().unwrap().to_string();
        let last = tampered.pop().unwrap();
        tampered.push(if last == 'A' { 'B' } else { 'A' });
        let values = [sealed.clone(), sealed, Value::String(tampered), json!({ "name": "Plain" }), json!("not sealed")];
        assert_eq!(tally(values), [2, 1, 2]);
        assert_eq!(tally([]), [0, 0, 0]);
    }

    #[test]
    fn a_new_key_is_made_only_where_nothing_would_be_locked_away() {
        // (env key, key file, accounts) -> may go on
        assert!(may_create_key(false, false, false), "a fresh installation");
        assert!(!may_create_key(false, false, true), "accounts but no key");
        assert!(may_create_key(false, true, true), "the key file is there");
        assert!(may_create_key(true, false, true), "the key comes from the environment");
        assert!(may_create_key(true, true, false));
    }

    #[tokio::test]
    async fn the_checked_loader_refuses_a_missing_key_when_accounts_exist() {
        if std::env::var("SITEMONITOR_DATA_KEY").is_ok_and(|v| !v.trim().is_empty()) {
            return; // the environment supplies a key, so nothing is checked
        }
        let Some(db) = crate::testdb::connect().await else { return };
        use sea_orm::TransactionTrait;
        let dir = std::env::temp_dir().join(format!("sm-vault-{}", uuid::Uuid::new_v4()));
        let file = dir.join("personnel.key");
        let txn = db.begin().await.unwrap();
        let id = uuid::Uuid::new_v4();
        txn.execute(Statement::from_sql_and_values(DbBackend::Postgres, "INSERT INTO users (id, name, role, phone, username) VALUES ($1, 'Test Keeper', 'OfficeAdmin', '', $2)", vec![id.into(), format!("test-{id}").into()]))
            .await
            .unwrap();
        assert!(has_accounts(&txn).await.unwrap());
        let err = check_key_allowed(&txn, &file).await.unwrap_err().to_string();
        assert!(err.contains("is missing") && err.contains("backend new-key"), "{err}");
        txn.rollback().await.unwrap();
        // The refusal made nothing. (The other half, no accounts, is the decision test above; the
        // process-wide key cannot be loaded twice, and the shared test database may hold accounts.)
        assert!(!dir.exists());
    }

    #[test]
    fn new_key_refuses_while_a_key_file_exists() {
        if std::env::var("SITEMONITOR_DATA_KEY").is_ok_and(|v| !v.trim().is_empty()) {
            return;
        }
        let dir = std::env::temp_dir().join(format!("sm-vault-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("personnel.key");
        std::fs::write(&file, "keep me").unwrap();
        assert!(new_key(&file).unwrap_err().to_string().contains("already exists"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "keep me");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_existing_never_creates_a_key() {
        if std::env::var("SITEMONITOR_DATA_KEY").is_ok_and(|v| !v.trim().is_empty()) {
            return; // the environment supplies a key, so no file is read
        }
        let dir = std::env::temp_dir().join(format!("sm-vault-{}", uuid::Uuid::new_v4()));
        let file = dir.join("personnel.key");
        let err = load_existing(&file).unwrap_err().to_string();
        assert!(err.contains("does not exist"), "{err}");
        assert!(!dir.exists(), "load_existing created {}", dir.display());
    }

    #[tokio::test]
    async fn plain_counts_spot_unsealed_requests_and_replies() {
        use sea_orm::TransactionTrait;
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let Some(user) = txn.query_one(sql("SELECT id FROM users LIMIT 1")).await.unwrap().map(|r| r.try_get::<uuid::Uuid>("", "id").unwrap()) else { return };
        let before = plain_counts(&txn).await.unwrap();
        let sealed = seal(&json!({ "reason": "test" })).unwrap();
        let sealed_text = sealed.as_str().unwrap().to_string();
        for data in [sealed, json!({ "reason": "plain" })] {
            txn.execute(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO profile_change_requests (id, worker_id, requested_by_name, data, fields) VALUES (gen_random_uuid(), gen_random_uuid(), 'Test', $1, '')",
                [data.into()],
            ))
            .await
            .unwrap();
        }
        for (key, body) in [("vault-test-sealed", sealed_text.into_bytes()), ("vault-test-plain", b"{\"id\":1}".to_vec()), ("vault-test-empty", vec![])] {
            txn.execute(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO idempotency_keys (user_id, key, method, path, status, body) VALUES ($1, $2, 'POST', '/test', 200, $3)",
                [user.into(), key.into(), body.into()],
            ))
            .await
            .unwrap();
        }
        let after = plain_counts(&txn).await.unwrap();
        txn.rollback().await.unwrap();
        let delta = |k: &str| after[k].as_i64().unwrap() - before[k].as_i64().unwrap();
        assert_eq!([delta("profile_requests"), delta("profile_requests_plain"), delta("replies"), delta("replies_plain")], [2, 1, 2, 1]);
    }
}
