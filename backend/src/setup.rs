//! First-time setup. A fresh installation has no accounts: whoever installs it
//! creates the first Office Admin on the setup screen, proving they control the
//! server with a one-time setup code. The code exists only in a private file
//! next to the uploads folder (`setup-code.txt`), never in Git, the database or
//! the log. It lasts an hour (a new one replaces it), works once, and setup
//! never reopens once done.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use argon2::password_hash::rand_core::{OsRng, RngCore};
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use axum::Json;
use sea_orm::{ActiveModelTrait, ConnectionTrait, DatabaseBackend, Set, Statement, TransactionTrait};
use sha2::{Digest, Sha256};
use shared::access::password_problem;
use shared::api::SetupRequest;
use shared::ws::DataScope;
use shared::UserRole;
use uuid::Uuid;

use crate::auth;
use crate::convert::{enc, to_json};
use crate::entities::user;
use crate::error::{AppError, AppResult};
use crate::routes::users::username_ok;
use crate::state::AppState;

const LIFETIME: Duration = Duration::from_secs(60 * 60);
/// Letters and digits that can't be misread (no 0/O or 1/I): 16 of them carry 80 bits.
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// The current setup code: only its hash and expiry are kept in memory.
#[derive(Clone)]
pub struct SetupGate {
    file: PathBuf,
    code: Arc<Mutex<Option<(String, Instant)>>>,
}

impl SetupGate {
    /// The code file sits beside the uploads folder (`data/setup-code.txt` by default).
    pub fn new(upload_dir: &Path) -> Self {
        let file = upload_dir.parent().map(Path::to_path_buf).unwrap_or_default().join("setup-code.txt");
        SetupGate { file, code: Arc::default() }
    }

    /// While setup waits, keeps a valid code in the file, writing a new one when
    /// there is none yet or the last one expired.
    pub fn ensure(&self) -> AppResult<()> {
        let mut slot = self.code.lock().map_err(|_| AppError::Internal(anyhow::anyhow!("setup code lock poisoned")))?;
        if slot.as_ref().is_some_and(|(_, until)| Instant::now() < *until) {
            return Ok(());
        }
        let code = new_code();
        write_private(&self.file, &code)
            .map_err(|e| AppError::Internal(anyhow::anyhow!("could not write the setup code to {}: {e}", self.file.display())))?;
        *slot = Some((digest(&code), Instant::now() + LIFETIME));
        tracing::warn!(
            "First-time setup is waiting for the first administrator. The one-time setup code is in {} (valid for 60 minutes).",
            self.file.display()
        );
        Ok(())
    }

    fn accepts(&self, code: &str) -> bool {
        let current = self.code.lock().ok().and_then(|s| s.clone());
        current.is_some_and(|(hash, until)| Instant::now() < until && hash == digest(code))
    }

    /// The code is spent: forget it and remove its file.
    fn finish(&self) {
        if let Ok(mut slot) = self.code.lock() {
            *slot = None;
        }
        let _ = std::fs::remove_file(&self.file);
    }
}

/// `XXXX-XXXX-XXXX-XXXX` from the unambiguous alphabet.
fn new_code() -> String {
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    // 256 is a multiple of 32, so every character is equally likely.
    let chars: Vec<char> = bytes.iter().map(|b| ALPHABET[(b % 32) as usize] as char).collect();
    chars.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

/// Case, spaces and dashes don't matter when typing the code.
fn digest(code: &str) -> String {
    let clean: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();
    Sha256::digest(clean.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Writes the code readable only by the server's own account where the OS allows
/// (Unix: mode 600; Windows: the folder's inherited, per-user permissions).
fn write_private(path: &Path, code: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let _ = std::fs::remove_file(path);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let text = format!(
        "Service 5 Management first-time setup code. It works once and expires 60 minutes after it was written;\n\
         reopening the setup screen after that writes a new one here. Keep it private.\n\n{code}\n"
    );
    options.open(path)?.write_all(text.as_bytes())
}

/// Whether this installation already has its first administrator.
pub async fn is_done(db: &impl ConnectionTrait) -> AppResult<bool> {
    let row = db
        .query_one(Statement::from_string(DatabaseBackend::Postgres, "SELECT EXISTS (SELECT 1 FROM installation_setup) AS done"))
        .await?;
    Ok(row.map(|r| r.try_get::<bool>("", "done")).transpose()?.unwrap_or(false))
}

/// HTTPS as reported by the reverse proxy in front of a production server.
fn over_https(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("https"))
}

fn already_done() -> AppError {
    AppError::forbidden("Service 5 Management is already set up. Sign in instead.")
}

/// `POST /api/setup` — public, once per installation: creates the first Office
/// Admin from the setup screen and signs them in.
pub async fn complete(State(state): State<AppState>, headers: HeaderMap, Json(req): Json<SetupRequest>) -> AppResult<Response> {
    if is_done(&state.db).await? {
        return Err(already_done());
    }
    if auth::production() && !over_https(&headers) {
        return Err(AppError::forbidden(
            "For security, finish setup over HTTPS (through the reverse proxy), not a plain http:// address.",
        ));
    }
    if !state.setup.accepts(&req.code) {
        // 403, not 401: nobody is signed in yet, so "session ended" would mislead.
        return Err(AppError::forbidden(
            "That setup code isn't right or has expired. Use the newest code in setup-code.txt on the server.",
        ));
    }
    let name = req.name.trim().to_string();
    let username = req.username.trim().to_lowercase();
    if name.is_empty() {
        return Err(AppError::bad("Please enter your name."));
    }
    if !username_ok(&username) {
        return Err(AppError::bad("Please enter a username of 3 to 40 letters, digits, dots, dashes or underscores (no spaces)."));
    }
    if let Some(p) = password_problem(&req.password, &username) {
        return Err(AppError::bad(p));
    }
    let hash = auth::hash_blocking(req.password).await?;

    // The lock and the one-row table's primary key let exactly one request win.
    let txn = state.db.begin().await?;
    auth::lock_accounts(&txn).await?;
    if is_done(&txn).await? {
        return Err(already_done());
    }
    let id = Uuid::new_v4();
    let admin = user::ActiveModel {
        id: Set(id),
        name: Set(name),
        role: Set(enc(&UserRole::OfficeAdmin)),
        phone: Set(String::new()),
        username: Set(username),
        assigned_area_ids: Set(to_json(&Vec::<Uuid>::new())),
        is_active: Set(true),
        password_hash: Set(Some(hash)),
        must_change_password: Set(false),
        permission_overrides: Set(serde_json::json!({})),
        last_sign_in_at: Set(None),
        last_workspace: Set(None),
        appearance: Set(serde_json::json!({})),
    }
    .insert(&txn)
    .await?;
    txn.execute(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        "INSERT INTO installation_setup (id, completed_at, first_admin_id) VALUES (1, now(), $1)",
        [id.into()],
    ))
    .await?;
    auth::audit(&txn, id, id, "First administrator created at first-time setup").await?;
    txn.commit().await?;
    state.setup.finish();
    tracing::info!("first-time setup complete: the first administrator was created");
    state.hub.changed(&[DataScope::Users]).await;
    auth::open_session(&state.db, admin, &headers).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_unambiguous_and_forgiving_to_type() {
        let code = new_code();
        assert_eq!(code.len(), 19, "{code}");
        assert!(code.split('-').all(|g| g.len() == 4 && g.bytes().all(|b| ALPHABET.contains(&b))), "{code}");
        assert_ne!(new_code(), code);
        assert_eq!(digest(&code), digest(&code.to_lowercase().replace('-', " ")));
    }

    #[test]
    fn a_code_works_only_while_valid_and_only_once() {
        let dir = std::env::temp_dir().join(format!("sitemonitor-setup-{}", Uuid::new_v4()));
        let gate = SetupGate::new(&dir.join("uploads"));
        gate.ensure().unwrap();
        let written = std::fs::read_to_string(dir.join("setup-code.txt")).unwrap();
        let code = written.lines().last().unwrap().to_string();
        assert!(gate.accepts(&code));
        assert!(!gate.accepts("AAAA-AAAA-AAAA-AAAA"));
        // Asking again while it is valid keeps the same code.
        gate.ensure().unwrap();
        assert!(gate.accepts(&code));
        // Expired: refused, and the next ensure writes a different one.
        gate.code.lock().unwrap().as_mut().unwrap().1 = Instant::now() - Duration::from_secs(1);
        assert!(!gate.accepts(&code));
        gate.ensure().unwrap();
        assert!(!gate.accepts(&code));
        let fresh = std::fs::read_to_string(dir.join("setup-code.txt")).unwrap().lines().last().unwrap().to_string();
        assert!(gate.accepts(&fresh));
        gate.finish();
        assert!(!gate.accepts(&fresh));
        assert!(!dir.join("setup-code.txt").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn https_is_what_the_proxy_reports() {
        let mut h = HeaderMap::new();
        assert!(!over_https(&h));
        h.insert("x-forwarded-proto", "http".parse().unwrap());
        assert!(!over_https(&h));
        h.insert("x-forwarded-proto", "HTTPS, http".parse().unwrap());
        assert!(over_https(&h));
    }
}
