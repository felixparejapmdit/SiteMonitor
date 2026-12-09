//! Sign-in: Argon2 password hashes, server-side sessions (an HttpOnly cookie
//! for browsers or a Bearer token for API clients), a sign-in throttle, and
//! the middleware that keeps every non-public `/api` route behind a session.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration as StdDuration, Instant};

use argon2::password_hash::rand_core::{OsRng, RngCore};
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderValue};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::Engine;
use chrono::{Duration, Utc};
use sea_orm::{ActiveModelTrait, ConnectionTrait, DatabaseBackend, EntityTrait, IntoActiveModel, Set, Statement};
use sha2::{Digest, Sha256};
use shared::access::password_problem;
use shared::api::*;
use shared::ws::DataScope;
use shared::*;
use uuid::Uuid;

use crate::convert;
use crate::entities::{prelude::*, user};
use crate::error::{AppError, AppResult};
use crate::state::{AppState, CurrentUser};

/// How long a session lasts without use.
const SESSION_DAYS: i64 = 14;
/// Failed sign-ins allowed per username from one address before that address waits for it.
const MAX_FAILURES: u32 = 5;
/// Failed sign-ins per username from all addresses together before the account
/// waits everywhere: four addresses' worth, so a single device can't lock anyone
/// else out, while guessing from many addresses stays at 20 tries per 15 minutes.
const MAX_USERNAME_FAILURES: u32 = 20;
/// Failed sign-ins from one address (any usernames) before it waits too.
const MAX_ADDRESS_FAILURES: u32 = 30;
const LOCKOUT: StdDuration = StdDuration::from_secs(15 * 60);
/// Password for the seeded demo accounts (shown on the sign-in page in demo mode).
pub const DEMO_PASSWORD: &str = "SiteMonitor-demo";

pub fn demo_mode() -> bool {
    std::env::var("SITEMONITOR_DEMO").map(|v| v == "1" || v.eq_ignore_ascii_case("true")).unwrap_or(false)
}

/// `SITEMONITOR_PRODUCTION=1`: a real installation (refuses demo mode and
/// sample resets; first-time setup only over HTTPS).
pub fn production() -> bool {
    std::env::var("SITEMONITOR_PRODUCTION").map(|v| v == "1" || v.eq_ignore_ascii_case("true")).unwrap_or(false)
}

fn secure_cookies() -> bool {
    std::env::var("SITEMONITOR_SECURE_COOKIES").map(|v| v == "1").unwrap_or(false)
}

// ------------------------------------------------------------------ passwords

pub fn hash_password(password: &str) -> AppResult<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| AppError::Internal(anyhow::anyhow!("hashing failed: {e}")))
}

fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).map(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok()).unwrap_or(false)
}

/// Hashing is deliberately slow; keep it off the async workers.
pub async fn hash_blocking(password: String) -> AppResult<String> {
    tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!(e)))?
}

/// What an unknown username is verified against, so the answer takes as long as for a real account.
/// It must parse and use the same Argon2 settings as `hash_password` (a test checks both); it is not any account's hash.
const DUMMY_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRzb21lc2FsdA$5V6ZpRMLEJdGJ0vKpFbLz0mZsXv3wCwq0V0FfE7rT3s";

async fn verify_blocking(password: String, hash: Option<String>) -> bool {
    // Unknown accounts still pay for one verify so timing doesn't reveal which usernames exist.
    let hash = hash.unwrap_or_else(|| DUMMY_HASH.into());
    tokio::task::spawn_blocking(move || verify_password(&password, &hash)).await.unwrap_or(false)
}

/// A readable one-time password, e.g. `kite-7342-amber`.
pub fn temporary_password() -> String {
    const WORDS: [&str; 16] = [
        "amber", "cedar", "delta", "ember", "fern", "harbor", "iris", "jade", "kite", "lotus", "maple", "nova", "orchid",
        "pine", "river", "sage",
    ];
    let mut b = [0u8; 4];
    OsRng.fill_bytes(&mut b);
    let n = u16::from_le_bytes([b[2], b[3]]) % 9000 + 1000;
    format!("{}-{n}-{}", WORDS[(b[0] % 16) as usize], WORDS[(b[1] % 16) as usize])
}

// ------------------------------------------------------------------ sessions

fn token_hash(token: &str) -> String {
    Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Session token from `Authorization: Bearer …` or the session cookie.
pub fn token_from(headers: &HeaderMap) -> Option<String> {
    if let Some(t) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    {
        return Some(t.trim().to_string());
    }
    headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|c| {
        let (k, v) = c.trim().split_once('=')?;
        (k == SESSION_COOKIE && !v.is_empty()).then(|| v.to_string())
    })
}

fn cookie(token: &str, max_age: i64) -> HeaderValue {
    let secure = if secure_cookies() { "; Secure" } else { "" };
    HeaderValue::from_str(&format!("{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}"))
        .expect("cookie is ASCII")
}

pub(crate) async fn start_session(db: &impl ConnectionTrait, user_id: Uuid, user_agent: &str) -> AppResult<String> {
    let mut raw = [0u8; 32];
    OsRng.fill_bytes(&mut raw);
    let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw);
    let now = Utc::now();
    db.execute(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        "INSERT INTO sessions (id, user_id, token_hash, created_at, last_seen_at, expires_at, user_agent) VALUES ($1,$2,$3,$4,$4,$5,$6)",
        [
            Uuid::new_v4().into(),
            user_id.into(),
            token_hash(&token).into(),
            now.into(),
            (now + Duration::days(SESSION_DAYS)).into(),
            user_agent.chars().take(200).collect::<String>().into(),
        ],
    ))
    .await?;
    Ok(token)
}

/// The signed-in, active user for a token; slides the expiry while in use.
pub async fn user_for_token(db: &impl ConnectionTrait, token: &str) -> AppResult<Option<user::Model>> {
    let hash = token_hash(token);
    let row = db
        .query_one(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT user_id, last_seen_at FROM sessions WHERE token_hash = $1 AND expires_at > now()",
            [hash.clone().into()],
        ))
        .await?;
    let Some(row) = row else { return Ok(None) };
    let user_id: Uuid = row.try_get("", "user_id")?;
    let last_seen: chrono::DateTime<Utc> = row.try_get("", "last_seen_at")?;
    if Utc::now() - last_seen > Duration::hours(1) {
        db.execute(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE sessions SET last_seen_at = now(), expires_at = now() + make_interval(days => $2) WHERE token_hash = $1",
            [hash.into(), (SESSION_DAYS as i32).into()],
        ))
        .await?;
    }
    Ok(Users::find_by_id(user_id).one(db).await?.filter(|u| u.is_active))
}

/// Signs a person out everywhere, optionally keeping one session.
pub async fn end_sessions(db: &impl ConnectionTrait, user_id: Uuid, keep_token: Option<&str>) -> AppResult<()> {
    let keep = keep_token.map(token_hash).unwrap_or_default();
    db.execute(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        "DELETE FROM sessions WHERE user_id = $1 AND token_hash <> $2",
        [user_id.into(), keep.into()],
    ))
    .await?;
    Ok(())
}

/// Ends one session; returns whose it was.
async fn end_session(db: &impl ConnectionTrait, token: &str) -> AppResult<Option<Uuid>> {
    let row = db
        .query_one(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "DELETE FROM sessions WHERE token_hash = $1 RETURNING user_id",
            [token_hash(token).into()],
        ))
        .await?;
    Ok(row.map(|r| r.try_get("", "user_id")).transpose()?)
}

/// Serializes account and access changes, and first-time setup, for the rest
/// of the transaction, so concurrent requests can't both pass a "keep one
/// administrator" check or both create the first administrator.
pub async fn lock_accounts(txn: &impl ConnectionTrait) -> AppResult<()> {
    txn.execute_unprepared("SELECT pg_advisory_xact_lock(7342001)").await?;
    Ok(())
}

/// Records an access or account change for the audit list.
pub async fn audit(db: &impl ConnectionTrait, actor: Uuid, target: Uuid, summary: &str) -> AppResult<()> {
    db.execute(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        "INSERT INTO access_audit (id, at, actor_id, target_id, summary) VALUES ($1, now(), $2, $3, $4)",
        [Uuid::new_v4().into(), actor.into(), target.into(), summary.to_string().into()],
    ))
    .await?;
    Ok(())
}

// ------------------------------------------------------------------ throttle

/// Failure counters per username and address, per username and per address
/// (in memory: reset when the server restarts).
#[derive(Clone, Default)]
pub struct LoginThrottle(Arc<Mutex<HashMap<String, (u32, Instant)>>>);

/// The counters a sign-in counts against: this username from this address,
/// this username from anywhere, and this address (none for the server's own
/// machine, so a local proxy or the test suite never locks everyone out).
fn throttle_keys(username: &str, ip: Option<IpAddr>) -> (String, String, Option<String>) {
    let ip = ip.map(|i| i.to_canonical());
    let at = ip.map(|i| i.to_string()).unwrap_or_default();
    (format!("pair:{username}|{at}"), format!("user:{username}"), ip.filter(|i| !i.is_loopback()).map(|i| format!("address:{i}")))
}

impl LoginThrottle {
    /// Counts this attempt as a miss before its password is checked, in one
    /// step, so attempts sent in parallel see each other; or returns the
    /// minutes to wait (counting nothing) when a limit is already reached.
    fn reserve(&self, username: &str, ip: Option<IpAddr>) -> Option<u64> {
        let (pair, account, address) = throttle_keys(username, ip);
        let limits = [(Some(pair), MAX_FAILURES), (Some(account), MAX_USERNAME_FAILURES), (address, MAX_ADDRESS_FAILURES)];
        let limits: Vec<(String, u32)> = limits.into_iter().filter_map(|(key, max)| Some((key?, max))).collect();
        let mut map = self.0.lock().ok()?;
        let wait = limits.iter().find_map(|(key, max)| {
            let (fails, since) = map.get(key)?;
            let left = LOCKOUT.checked_sub(since.elapsed())?;
            (*fails >= *max).then(|| left.as_secs() / 60 + 1)
        });
        if wait.is_some() {
            return wait;
        }
        // Many made-up usernames must not grow this without end.
        if map.len() > 10_000 {
            map.retain(|_, (_, at)| at.elapsed() <= LOCKOUT);
        }
        for (key, _) in limits {
            let e = map.entry(key).or_insert((0, Instant::now()));
            if e.1.elapsed() > LOCKOUT {
                *e = (0, Instant::now());
            }
            e.0 += 1;
            e.1 = Instant::now();
        }
        None
    }
    /// The right password clears this address's misses for the account. The
    /// account-wide and address counts give back only this attempt, so a correct
    /// sign-in between guesses from elsewhere never hands them a fresh allowance.
    fn succeeded(&self, username: &str, ip: Option<IpAddr>) {
        let (pair, account, address) = throttle_keys(username, ip);
        if let Ok(mut map) = self.0.lock() {
            map.remove(&pair);
            for key in [Some(account), address].into_iter().flatten() {
                if let Some(e) = map.get_mut(&key) {
                    e.0 = e.0.saturating_sub(1);
                }
            }
        }
    }
}

fn too_many(mins: u64) -> AppError {
    AppError::TooMany(format!("Too many attempts. For your security, try again in {mins} minute{}.", if mins == 1 { "" } else { "s" }))
}

#[cfg(test)]
mod throttle_tests {
    use super::*;

    fn at(ip: &str) -> Option<IpAddr> {
        Some(ip.parse().unwrap())
    }

    /// Tries that each get their password checked (a wrong one stays counted).
    fn miss(t: &LoginThrottle, username: &str, ip: Option<IpAddr>, times: u32) {
        for _ in 0..times {
            assert_eq!(t.reserve(username, ip), None, "{username} may still try");
        }
    }

    #[test]
    fn five_misses_lock_a_username_from_that_address_only() {
        let t = LoginThrottle::default();
        miss(&t, "ana", at("192.168.1.20"), MAX_FAILURES);
        let mins = t.reserve("ana", at("192.168.1.20")).expect("locked after five misses");
        assert!((1..=16).contains(&mins), "{mins}");
        assert!(t.reserve("ana", at("::ffff:192.168.1.20")).is_some(), "the same address written as IPv6");
        // The person's own device elsewhere, and other usernames from this address, carry on.
        assert_eq!(t.reserve("ana", at("192.168.1.21")), None);
        assert_eq!(t.reserve("ben", at("192.168.1.20")), None);
    }

    #[test]
    fn wrong_current_passwords_lock_the_password_change_too() {
        // change_password reserves (lowercased username) before checking the current password and
        // calls succeeded() only once it matched: the same counters as sign-in.
        let t = LoginThrottle::default();
        miss(&t, "ana", at("192.168.1.20"), MAX_FAILURES);
        // The next try, even with the right password, is refused before it is checked,
        // and stays refused (a refusal counts nothing and clears nothing).
        for _ in 0..3 {
            assert!(t.reserve("ana", at("192.168.1.20")).is_some(), "refused inside the window");
        }
    }

    #[test]
    fn the_right_password_clears_that_addresss_misses() {
        let t = LoginThrottle::default();
        miss(&t, "ana", at("192.168.1.20"), MAX_FAILURES - 1);
        assert_eq!(t.reserve("ana", at("192.168.1.20")), None, "the fifth try, with the right password");
        t.succeeded("ana", at("192.168.1.20"));
        miss(&t, "ana", at("192.168.1.20"), MAX_FAILURES);
        assert!(t.reserve("ana", at("192.168.1.20")).is_some(), "five misses since the success");
    }

    #[test]
    fn attempts_in_flight_count_before_their_passwords_are_checked() {
        let t = LoginThrottle::default();
        // Fifty guesses sent at once: only five get their password checked (R03).
        let checked = std::thread::scope(|s| {
            let tries: Vec<_> = (0..50).map(|_| s.spawn(|| t.reserve("ana", at("192.168.1.40")).is_none())).collect();
            tries.into_iter().map(|h| h.join().unwrap()).filter(|ok| *ok).count()
        });
        assert_eq!(checked, MAX_FAILURES as usize);
    }

    #[test]
    fn misses_from_many_addresses_lock_the_account_everywhere() {
        let t = LoginThrottle::default();
        for i in 1..MAX_USERNAME_FAILURES {
            miss(&t, "ana", at(&format!("10.0.0.{i}")), 1);
        }
        // A correct sign-in in between gives back only its own try...
        assert_eq!(t.reserve("ana", at("10.0.0.1")), None);
        t.succeeded("ana", at("10.0.0.1"));
        miss(&t, "ana", at("10.0.0.200"), 1);
        // ...never a fresh allowance for the guessers.
        assert!(t.reserve("ana", at("10.0.1.1")).is_some(), "a fresh address waits too");
        assert!(t.reserve("ana", at("127.0.0.1")).is_some(), "and so does this machine");
        assert_eq!(t.reserve("ben", at("10.0.1.1")), None);
    }

    #[test]
    fn thirty_misses_lock_an_address_but_never_this_machine() {
        let t = LoginThrottle::default();
        for i in 1..=MAX_ADDRESS_FAILURES {
            miss(&t, &format!("user{i}"), at("192.168.1.30"), 1);
        }
        assert!(t.reserve("someone", at("192.168.1.30")).is_some(), "any username from that address");
        assert_eq!(t.reserve("someone", at("192.168.1.31")), None);
        // Loopback (a proxy on this machine, the test suite) has no address limit...
        for i in 0..MAX_ADDRESS_FAILURES * 2 {
            miss(&t, &format!("guess{i}"), at("127.0.0.1"), 1);
        }
        assert_eq!(t.reserve("someone", at("127.0.0.1")), None);
        assert_eq!(t.reserve("someone", at("::ffff:127.0.0.1")), None);
        // ...but a username still locks there after five misses.
        miss(&t, "ana", at("127.0.0.1"), MAX_FAILURES);
        assert!(t.reserve("ana", at("127.0.0.1")).is_some());
    }
}

// ------------------------------------------------------------------ middleware

/// Requires a valid session for every route it wraps. While a password change
/// is pending, only the account endpoints are allowed.
pub async fn guard(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let Some(token) = token_from(req.headers()) else {
        return AppError::Unauthorized("Please sign in to continue.".into()).into_response();
    };
    let user = match user_for_token(&state.db, &token).await.map(|u| u.map(convert::user)) {
        Ok(Some(Some(u))) => u,
        Ok(Some(None)) => return convert::unreadable("account").into_response(),
        Ok(None) => return AppError::Unauthorized("Your session has ended. Please sign in again.".into()).into_response(),
        Err(e) => return e.into_response(),
    };
    let path = req.uri().path().to_string();
    if user.must_change_password && !(path.ends_with("/auth/me") || path.ends_with("/auth/password")) {
        return AppError::forbidden("Please choose a new password before continuing.").into_response();
    }
    // Deny by default: a Maytungkulin reaches their own portal and account, nothing else.
    if user.role == UserRole::Maytungkulin && !portal_route(req.method().as_str(), &path) {
        return AppError::forbidden("This part of Service 5 Management is for the estate team.").into_response();
    }
    req.extensions_mut().insert(user);
    next.run(req).await
}

/// Every route a Maytungkulin's portal uses (the public sign-in routes aside).
fn portal_route(method: &str, path: &str) -> bool {
    let p = path.strip_prefix("/api").unwrap_or(path);
    match (method, p) {
        ("GET", "/portal" | "/notifications") => true,
        ("POST", "/auth/password" | "/portal/job-orders/requests" | "/portal/profile-requests") => true,
        ("PUT", "/auth/appearance") => true,
        ("POST", _) => p.strip_prefix("/notifications/").and_then(|r| r.strip_suffix("/dismiss")).is_some_and(|id| Uuid::parse_str(id).is_ok()),
        _ => false,
    }
}

// ------------------------------------------------------------------ handlers

/// `GET /api/auth/options` — public: whether first-time setup is waiting, and
/// the demo accounts (demo mode only).
pub async fn options(State(state): State<AppState>) -> AppResult<Json<AuthOptions>> {
    let setup_needed = !crate::setup::is_done(&state.db).await?;
    if setup_needed {
        // A code expires after an hour; the setup screen asking again writes a new one.
        state.setup.ensure()?;
    }
    if !demo_mode() {
        return Ok(Json(AuthOptions { setup_needed, ..Default::default() }));
    }
    let mut demo_accounts: Vec<DemoAccount> = Users::find()
        .all(&state.db)
        .await?
        .into_iter()
        .filter(|u| u.is_active)
        .filter_map(|u| Some(DemoAccount { name: u.name, role: convert::try_dec(&u.role)?, username: u.username }))
        .collect();
    demo_accounts.sort_by_key(|a| (UserRole::ALL.iter().position(|r| *r == a.role), a.name.clone()));
    Ok(Json(AuthOptions { demo_accounts, demo_password: Some(DEMO_PASSWORD.into()), setup_needed }))
}

/// `POST /api/auth/login`
pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    client: Option<axum::Extension<crate::net::Client>>,
    Json(req): Json<LoginRequest>,
) -> AppResult<Response> {
    let ip = client.map(|axum::Extension(c)| c.ip);
    let username = req.username.trim().to_lowercase();
    if username.is_empty() || req.password.is_empty() {
        return Err(AppError::bad("Please enter your username and password."));
    }
    if let Some(mins) = state.throttle.reserve(&username, ip) {
        return Err(too_many(mins));
    }
    let found = state
        .db
        .query_one(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT id FROM users WHERE lower(username) = $1",
            [username.clone().into()],
        ))
        .await?;
    let row = match found {
        Some(r) => Users::find_by_id(r.try_get::<Uuid>("", "id")?).one(&state.db).await?,
        None => None,
    };
    let ok = verify_blocking(req.password.clone(), row.as_ref().and_then(|u| u.password_hash.clone())).await;
    // A miss was counted when the attempt was reserved.
    let Some(row) = row.filter(|_| ok) else {
        return Err(AppError::Unauthorized("That username and password don't match. Please try again.".into()));
    };
    state.throttle.succeeded(&username, ip);
    if !row.is_active {
        return Err(AppError::forbidden("This account has been deactivated. Please contact the Office Admin."));
    }
    open_session(&state.db, row, &headers).await
}

/// Signs an account in: a new session, its cookie, and the sign-in time.
pub async fn open_session(db: &impl ConnectionTrait, row: user::Model, headers: &HeaderMap) -> AppResult<Response> {
    let ua = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let token = start_session(db, row.id, ua).await?;
    let mut a = row.into_active_model();
    a.last_sign_in_at = Set(Some(Utc::now()));
    let user = convert::user(a.update(db).await?).ok_or_else(|| convert::unreadable("account"))?;
    let mut res = Json(SessionResponse { user, token: token.clone() }).into_response();
    res.headers_mut().insert(header::SET_COOKIE, cookie(&token, SESSION_DAYS * 86_400));
    Ok(res)
}

/// `POST /api/auth/logout` — ends this session and clears the cookie.
pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Response> {
    if let Some(t) = token_from(&headers) {
        // The person's other tabs share this cookie, so their live connections end too.
        if let Some(user_id) = end_session(&state.db, &t).await? {
            state.hub.drop_user(user_id).await;
        }
    }
    let mut res = Json(serde_json::json!({ "ok": true })).into_response();
    res.headers_mut().insert(header::SET_COOKIE, cookie("", 0));
    Ok(res)
}

/// `GET /api/auth/me` — public: the signed-in person, or `null` when nobody
/// is (a normal answer on the sign-in page, so not an error).
pub async fn me(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Json<Option<User>>> {
    let Some(token) = token_from(&headers) else { return Ok(Json(None)) };
    let Some(u) = user_for_token(&state.db, &token).await? else { return Ok(Json(None)) };
    Ok(Json(Some(convert::user(u).ok_or_else(|| convert::unreadable("account"))?)))
}

/// `PUT /api/auth/appearance` — my own look (Settings → Appearance). Anyone
/// signed in may change their own; it never touches anyone else's account.
pub async fn save_appearance(State(state): State<AppState>, me: CurrentUser, Json(a): Json<Appearance>) -> AppResult<axum::http::StatusCode> {
    state
        .db
        .execute(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE users SET appearance = $1 WHERE id = $2",
            [serde_json::to_value(a).unwrap_or_default().into(), me.0.id.into()],
        ))
        .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// `POST /api/auth/password` — change my own password; signs out my other devices.
pub async fn change_password(
    State(state): State<AppState>,
    me: CurrentUser,
    headers: HeaderMap,
    client: Option<axum::Extension<crate::net::Client>>,
    Json(req): Json<ChangePasswordRequest>,
) -> AppResult<Json<User>> {
    let row = Users::find_by_id(me.0.id).one(&state.db).await?.ok_or_else(|| AppError::not_found("account"))?;
    // Guesses at the current password count against the same limits as sign-in.
    let (username, ip) = (row.username.to_lowercase(), client.map(|axum::Extension(c)| c.ip));
    if let Some(mins) = state.throttle.reserve(&username, ip) {
        return Err(too_many(mins));
    }
    if !verify_blocking(req.current_password.clone(), row.password_hash.clone()).await {
        return Err(AppError::bad("Your current password isn't right."));
    }
    state.throttle.succeeded(&username, ip);
    if let Some(problem) = password_problem(&req.new_password, &row.username) {
        return Err(AppError::bad(problem));
    }
    if req.new_password == req.current_password {
        return Err(AppError::bad("Choose a password you haven't just used."));
    }
    let hash = hash_blocking(req.new_password.clone()).await?;
    let mut a = row.into_active_model();
    a.password_hash = Set(Some(hash));
    a.must_change_password = Set(false);
    let saved = a.update(&state.db).await?;
    end_sessions(&state.db, saved.id, token_from(&headers).as_deref()).await?;
    audit(&state.db, saved.id, saved.id, "Changed their own password; other devices signed out").await?;
    state.hub.changed(&[DataScope::Users]).await;
    // Their other devices' live connections end with their sessions; this page reconnects.
    state.hub.drop_user(saved.id).await;
    Ok(Json(convert::user(saved).ok_or_else(|| convert::unreadable("account"))?))
}

// ------------------------------------------------------------------ bootstrap

/// Reports active accounts that have no password (they can't sign in). Nothing
/// is changed: no account ever receives a shared default password.
pub async fn ensure_passwords(db: &impl ConnectionTrait) -> AppResult<()> {
    let missing = db
        .query_one(Statement::from_string(
            DatabaseBackend::Postgres,
            "SELECT count(*) AS n FROM users WHERE password_hash IS NULL AND is_active",
        ))
        .await?
        .map(|r| r.try_get::<i64>("", "n"))
        .transpose()?
        .unwrap_or(0);
    if missing > 0 {
        tracing::warn!(
            "{missing} active account(s) have no password and can't sign in. Reset it on the People page, or run: backend set-password <username> <password>"
        );
    }
    Ok(())
}

/// `backend set-password <username> <password>` — recovery from the command line.
pub async fn set_password_cli(db: &impl ConnectionTrait, username: &str, password: &str) -> anyhow::Result<()> {
    if let Some(p) = password_problem(password, username) {
        anyhow::bail!("{p}");
    }
    let hash = hash_password(password).map_err(|e| anyhow::anyhow!("{e}"))?;
    let res = db
        .execute(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE users SET password_hash = $1, must_change_password = FALSE, is_active = TRUE WHERE lower(username) = lower($2)",
            [hash.into(), username.to_string().into()],
        ))
        .await?;
    if res.rows_affected() == 0 {
        anyhow::bail!("no account uses {username}");
    }
    // Recovery signs everyone out, an intruder who changed the password included.
    db.execute(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        "DELETE FROM sessions WHERE user_id IN (SELECT id FROM users WHERE lower(username) = lower($1))",
        [username.to_string().into()],
    ))
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_maytungkulin_reaches_only_the_portal() {
        for (m, p) in [("GET", "/api/portal"), ("GET", "/notifications"), ("POST", "/api/auth/password"), ("PUT", "/api/auth/appearance"),
            ("POST", "/api/portal/profile-requests"), ("POST", "/api/portal/job-orders/requests"), ("POST", "/api/notifications/00000000-0000-0000-0000-000000000001/dismiss")] {
            assert!(portal_route(m, p), "{m} {p}");
        }
        for (m, p) in [("GET", "/api/users"), ("GET", "/api/workers"), ("GET", "/api/settings"), ("PUT", "/api/auth/workspace"), ("GET", "/api/job-orders"),
            ("POST", "/api/profile-requests/x/approve"), ("POST", "/api/notifications/x/dismiss"), ("PUT", "/api/portal"), ("GET", "/api/portal/../users"), ("GET", "/api/work-items")] {
            assert!(!portal_route(m, p), "{m} {p}");
        }
    }

    #[test]
    fn hashes_verify_and_tokens_parse() {
        let h = hash_password("correct horse battery").unwrap();
        assert!(verify_password("correct horse battery", &h));
        assert!(!verify_password("wrong horse battery", &h));
        let mut headers = HeaderMap::new();
        headers.insert(header::COOKIE, HeaderValue::from_static("theme=dark; sm_session=abc123"));
        assert_eq!(token_from(&headers).as_deref(), Some("abc123"));
        headers.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer xyz"));
        assert_eq!(token_from(&headers).as_deref(), Some("xyz"));
        let t = temporary_password();
        assert!(password_problem(&t, "").is_none(), "{t}");
    }

    #[test]
    fn the_dummy_hash_parses_and_costs_what_a_real_hash_does() {
        let dummy = PasswordHash::new(DUMMY_HASH).expect("the dummy hash parses");
        let real_text = hash_password("a throwaway password").unwrap();
        let real = PasswordHash::new(&real_text).unwrap();
        assert_eq!((dummy.algorithm, dummy.version), (real.algorithm, real.version), "algorithm and version");
        let (d, r) = (argon2::Params::try_from(&dummy).unwrap(), argon2::Params::try_from(&real).unwrap());
        assert_eq!((d.m_cost(), d.t_cost(), d.p_cost()), (r.m_cost(), r.t_cost(), r.p_cost()), "memory, passes and lanes");
        assert_eq!(dummy.hash.map(|h| h.len()), real.hash.map(|h| h.len()), "output length");
        for password in ["", "anything", "correct horse battery", "SiteMonitor-demo"] {
            assert!(!verify_password(password, DUMMY_HASH), "{password:?}");
        }
    }

    #[tokio::test]
    async fn an_unknown_username_is_verified_and_refused() {
        assert!(!verify_blocking("anything".into(), None).await);
        assert!(!verify_blocking(DEMO_PASSWORD.into(), None).await);
    }

    #[tokio::test]
    async fn the_command_line_password_reset_signs_everyone_out() {
        use sea_orm::{ActiveModelTrait, TransactionTrait};
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let id = Uuid::new_v4();
        let username = format!("test-{}", id.simple());
        crate::entities::user::ActiveModel {
            id: Set(id),
            name: Set("Test person".into()),
            role: Set(convert::enc(&UserRole::SiteMonitor)),
            phone: Set(String::new()),
            username: Set(username.clone()),
            assigned_area_ids: Set(serde_json::json!([])),
            is_active: Set(true),
            password_hash: Set(None),
            must_change_password: Set(false),
            permission_overrides: Set(serde_json::json!({})),
            last_sign_in_at: Set(None),
            last_workspace: Set(None),
            appearance: Set(serde_json::json!({})),
            worker_id: Set(None),
        }
        .insert(&txn)
        .await
        .unwrap();
        let token = start_session(&txn, id, "test").await.unwrap();
        assert!(user_for_token(&txn, &token).await.unwrap().is_some());
        set_password_cli(&txn, &username, "a new password").await.unwrap();
        let signed_out = user_for_token(&txn, &token).await.unwrap().is_none();
        txn.rollback().await.unwrap();
        assert!(signed_out, "recovery ends every session, an intruder's included (R07)");
    }

    /// A session is refused once its `expires_at` has passed, and slides forward (14 days from now) when used after an hour idle.
    #[tokio::test]
    async fn an_expired_session_is_refused_and_a_used_one_slides() {
        use sea_orm::{ActiveModelTrait, TransactionTrait};
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let id = Uuid::new_v4();
        crate::entities::user::ActiveModel {
            id: Set(id),
            name: Set("Test person".into()),
            role: Set(convert::enc(&UserRole::SiteMonitor)),
            phone: Set(String::new()),
            username: Set(format!("test-{}", id.simple())),
            assigned_area_ids: Set(serde_json::json!([])),
            is_active: Set(true),
            password_hash: Set(None),
            must_change_password: Set(false),
            permission_overrides: Set(serde_json::json!({})),
            last_sign_in_at: Set(None),
            last_workspace: Set(None),
            appearance: Set(serde_json::json!({})),
            worker_id: Set(None),
        }
        .insert(&txn)
        .await
        .unwrap();
        let times = |token: &str| {
            let hash = token_hash(token);
            let txn = &txn;
            async move {
                let r = txn
                    .query_one(Statement::from_sql_and_values(DatabaseBackend::Postgres, "SELECT last_seen_at, expires_at FROM sessions WHERE token_hash = $1", [hash.into()]))
                    .await
                    .unwrap()
                    .unwrap();
                (r.try_get::<chrono::DateTime<Utc>>("", "last_seen_at").unwrap(), r.try_get::<chrono::DateTime<Utc>>("", "expires_at").unwrap())
            }
        };
        let age = |token: &str, last_seen: &str, expires: &str| {
            let (hash, last_seen, expires) = (token_hash(token), last_seen.to_string(), expires.to_string());
            let txn = &txn;
            async move {
                txn.execute(Statement::from_sql_and_values(DatabaseBackend::Postgres, format!("UPDATE sessions SET last_seen_at = {last_seen}, expires_at = {expires} WHERE token_hash = $1"), [hash.into()])).await.unwrap();
            }
        };
        // Past its expiry: refused, even though the person is active.
        let expired = start_session(&txn, id, "test").await.unwrap();
        age(&expired, "now() - interval '20 days'", "now() - interval '1 minute'").await;
        assert!(user_for_token(&txn, &expired).await.unwrap().is_none(), "a session past expires_at is refused");
        // Idle for over an hour but not expired: accepted, and the expiry slides to 14 days from now.
        let idle = start_session(&txn, id, "test").await.unwrap();
        age(&idle, "now() - interval '2 hours'", "now() + interval '1 day'").await;
        let before = times(&idle).await;
        assert!(user_for_token(&txn, &idle).await.unwrap().is_some(), "an unexpired session is accepted");
        let after = times(&idle).await;
        assert!(after.1 > before.1 + Duration::days(12) && after.1 <= Utc::now() + Duration::days(SESSION_DAYS) + Duration::minutes(1), "the expiry slid to about {SESSION_DAYS} days from now: {after:?}");
        assert!(after.0 > before.0 + Duration::hours(1), "last seen moved to now");
        // Used again within the hour: nothing is written (no write on every request).
        assert!(user_for_token(&txn, &idle).await.unwrap().is_some());
        assert_eq!(times(&idle).await, after, "a session seen in the last hour keeps its times");
        txn.rollback().await.unwrap();
    }
}
