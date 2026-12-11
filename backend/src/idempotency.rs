//! A write sent again after a timeout must not be saved twice (the offline
//! queue in `frontend/src/services/sync.rs` replays it). A write carrying
//! `x-idempotency-key` runs once per person and key; repeats get the first reply.
//!
//! Kept replies can hold personnel data, so they are sealed with the personnel
//! key (`services::vault`). One this key cannot open is not replayed: the
//! repeat gets 503 and the key is released, so the next attempt runs.

use axum::body::{to_bytes, Body, Bytes};
use axum::extract::{FromRequest, Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value};
use shared::api::ApiError;
use shared::User;
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::services::vault;
use crate::state::AppState;

pub const HEADER: &str = "x-idempotency-key";
/// A first attempt still unfinished after this long is taken to have died. The
/// body is read before the key is claimed, so this only has to outlast the
/// handler, including a write waiting on a restore's locks.
const ABANDONED_SECS: i64 = 600;
/// Bigger replies are returned but kept as their status alone (a repeat gets an empty body).
const MAX_STORED: usize = 1024 * 1024;

enum Claim {
    First,
    Done(u16, Option<String>, Vec<u8>),
    Busy,
    OtherRequest,
}

fn stmt(sql: &str, values: Vec<Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Postgres, sql, values)
}

/// The column allows 1 to 100 characters.
fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 100
}

async fn claim(db: &impl ConnectionTrait, user: Uuid, key: &str, method: &str, path: &str) -> AppResult<Claim> {
    let id = || -> Vec<Value> { vec![user.into(), key.into()] };
    db.execute(stmt(
        &format!(
            "DELETE FROM idempotency_keys WHERE user_id = $1 AND key = $2 AND status IS NULL AND created_at < now() - interval '{ABANDONED_SECS} seconds'"
        ),
        id(),
    ))
    .await?;
    let inserted = db
        .execute(stmt(
            "INSERT INTO idempotency_keys (user_id, key, method, path) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
            vec![user.into(), key.into(), method.into(), path.into()],
        ))
        .await?
        .rows_affected();
    if inserted == 1 {
        return Ok(Claim::First);
    }
    let Some(row) = db
        .query_one(stmt("SELECT method, path, status, content_type, body FROM idempotency_keys WHERE user_id = $1 AND key = $2", id()))
        .await?
    else {
        return Ok(Claim::Busy);
    };
    let (m, p): (String, String) = (row.try_get("", "method")?, row.try_get("", "path")?);
    if m != method || p != path {
        return Ok(Claim::OtherRequest);
    }
    Ok(match row.try_get::<Option<i16>>("", "status")? {
        Some(status) => Claim::Done(status as u16, row.try_get("", "content_type")?, row.try_get::<Option<Vec<u8>>>("", "body")?.unwrap_or_default()),
        None => Claim::Busy,
    })
}

/// What is kept of a successful reply: sealed, or empty when there is nothing
/// to keep or it is too big.
fn seal_reply(bytes: &[u8]) -> Vec<u8> {
    if bytes.is_empty() || bytes.len() > MAX_STORED {
        return Vec::new();
    }
    match vault::seal(&serde_json::Value::String(B64.encode(bytes))) {
        Ok(serde_json::Value::String(text)) => text.into_bytes(),
        _ => Vec::new(),
    }
}

/// A kept reply's bytes; `None` when this key cannot open it.
fn open_reply(kept: Vec<u8>) -> Option<Vec<u8>> {
    if kept.is_empty() {
        return Some(kept);
    }
    let text = String::from_utf8(kept).ok().filter(|t| vault::is_sealed(t))?;
    match vault::open(serde_json::Value::String(text)).ok()? {
        serde_json::Value::String(b64) => B64.decode(b64).ok(),
        _ => None,
    }
}

async fn save(db: &impl ConnectionTrait, user: Uuid, key: &str, status: u16, content_type: Option<String>, kept: Vec<u8>) -> AppResult<()> {
    db.execute(stmt(
        "UPDATE idempotency_keys SET status = $3, content_type = $4, body = $5 WHERE user_id = $1 AND key = $2",
        vec![user.into(), key.into(), (status as i16).into(), content_type.into(), kept.into()],
    ))
    .await?;
    Ok(())
}

fn replay(status: u16, content_type: Option<String>, body: Vec<u8>) -> Response {
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = StatusCode::from_u16(status).unwrap_or(StatusCode::OK);
    if let Some(v) = content_type.and_then(|c| HeaderValue::from_str(&c).ok()) {
        response.headers_mut().insert(header::CONTENT_TYPE, v);
    }
    response.headers_mut().insert("x-idempotent-replay", HeaderValue::from_static("1"));
    response
}

/// 503: the app keeps the write queued and tries again shortly.
fn still_saving() -> Response {
    (StatusCode::SERVICE_UNAVAILABLE, Json(ApiError { message: "Still saving this change. It will retry shortly.".into() })).into_response()
}

pub async fn layer(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let key = req.headers().get(HEADER).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let user = req.extensions().get::<User>().map(|u| u.id);
    let (Some(key), Some(user)) = (key, user) else { return next.run(req).await };
    if req.method() == Method::GET || req.method() == Method::HEAD {
        return next.run(req).await;
    }
    if !valid_key(&key) {
        return AppError::bad("Invalid request key.").into_response();
    }
    // The whole body before the claim, so a slow upload cannot hold the key
    // past ABANDONED_SECS (the general body limit applies).
    let (parts, body) = req.into_parts();
    let bytes = match Bytes::from_request(Request::from_parts(parts.clone(), body), &()).await {
        Ok(b) => b,
        Err(rejection) => return rejection.into_response(),
    };
    let (method, path) = (parts.method.to_string(), parts.uri.path().to_string());
    let req = Request::from_parts(parts, Body::from(bytes));
    match claim(&state.db, user, &key, &method, &path).await {
        Ok(Claim::First) => {}
        Ok(Claim::Done(status, content_type, kept)) => match open_reply(kept) {
            Some(body) => return replay(status, content_type, body),
            None => {
                // Sealed with another key, or damaged: free the key so the next attempt runs.
                tracing::warn!("a kept reply could not be opened with this personnel key");
                let _ = state
                    .db
                    .execute(stmt("DELETE FROM idempotency_keys WHERE user_id = $1 AND key = $2 AND status IS NOT NULL", vec![user.into(), key.as_str().into()]))
                    .await;
                return still_saving();
            }
        },
        Ok(Claim::Busy) => return still_saving(),
        Ok(Claim::OtherRequest) => return AppError::bad("This request key was already used for a different change.").into_response(),
        Err(e) => return e.into_response(),
    }

    let response = next.run(req).await;
    let (parts, body) = response.into_parts();
    let bytes = match to_bytes(body, usize::MAX).await {
        Ok(b) => b,
        Err(e) => {
            release(&state.db, user, &key).await;
            return AppError::Internal(anyhow::anyhow!("reading a reply: {e}")).into_response();
        }
    };
    if parts.status.is_success() {
        let kept = seal_reply(&bytes);
        // A reply kept as its status alone is replayed without a content type.
        let content_type = if kept.is_empty() { None } else { parts.headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(str::to_owned) };
        if let Err(e) = save(&state.db, user, &key, parts.status.as_u16(), content_type, kept).await {
            tracing::warn!(error = %e, "could not keep a write's reply for repeats");
        }
    } else {
        // Failed: a repeat runs again.
        release(&state.db, user, &key).await;
    }
    Response::from_parts(parts, Body::from(bytes))
}

async fn release(db: &impl ConnectionTrait, user: Uuid, key: &str) {
    let _ = db.execute(stmt("DELETE FROM idempotency_keys WHERE user_id = $1 AND key = $2", vec![user.into(), key.into()])).await;
}

#[cfg(test)]
mod tests {
    use sea_orm::TransactionTrait;

    use super::*;

    #[test]
    fn keys_are_1_to_100_characters() {
        assert!(!valid_key(""));
        assert!(valid_key("a"));
        assert!(valid_key(&"k".repeat(100)));
        assert!(!valid_key(&"k".repeat(101)));
    }

    #[test]
    fn kept_replies_are_sealed_and_open_byte_for_byte() {
        let reply = br#"{"name":"Test Person","phone":"0917 000 0000"}"#;
        let kept = seal_reply(reply);
        let text = String::from_utf8(kept.clone()).unwrap();
        assert!(vault::is_sealed(&text), "{text}");
        assert!(!text.contains("Test Person"));
        assert_eq!(open_reply(kept).unwrap(), reply.to_vec());
        // Nothing to keep, or too big: the status alone.
        assert!(seal_reply(b"").is_empty());
        assert!(seal_reply(&vec![b'x'; MAX_STORED + 1]).is_empty());
        assert_eq!(open_reply(Vec::new()), Some(Vec::new()));
        // Plain (kept before sealing), damaged or not text: never replayed.
        assert_eq!(open_reply(br#"{"id":1}"#.to_vec()), None);
        assert_eq!(open_reply(b"smv1:AAAA".to_vec()), None);
        assert_eq!(open_reply(vec![0xff, 0xfe]), None);
    }

    /// A user to own the test keys (the table refers to users); `None` skips.
    async fn some_user(db: &impl ConnectionTrait) -> Option<Uuid> {
        let row = db.query_one(stmt("SELECT id FROM users LIMIT 1", vec![])).await.unwrap()?;
        Some(row.try_get("", "id").unwrap())
    }

    #[tokio::test]
    async fn first_busy_other_request_and_release() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let Some(user) = some_user(&txn).await else { return };
        let key = "idem-test-busy";
        assert!(matches!(claim(&txn, user, key, "POST", "/api/test").await.unwrap(), Claim::First));
        assert!(matches!(claim(&txn, user, key, "POST", "/api/test").await.unwrap(), Claim::Busy));
        assert!(matches!(claim(&txn, user, key, "POST", "/api/other").await.unwrap(), Claim::OtherRequest));
        assert!(matches!(claim(&txn, user, key, "PUT", "/api/test").await.unwrap(), Claim::OtherRequest));
        release(&txn, user, key).await;
        assert!(matches!(claim(&txn, user, key, "POST", "/api/test").await.unwrap(), Claim::First));
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn an_abandoned_claim_is_taken_over_a_recent_one_is_not() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let Some(user) = some_user(&txn).await else { return };
        for (key, age, expected_first) in [("idem-test-abandoned", ABANDONED_SECS + 1, true), ("idem-test-recent", ABANDONED_SECS - 60, false)] {
            txn.execute(stmt(
                &format!("INSERT INTO idempotency_keys (user_id, key, method, path, created_at) VALUES ($1, $2, 'POST', '/api/test', now() - interval '{age} seconds')"),
                vec![user.into(), key.into()],
            ))
            .await
            .unwrap();
            let claimed = claim(&txn, user, key, "POST", "/api/test").await.unwrap();
            assert_eq!(matches!(claimed, Claim::First), expected_first, "{key}");
        }
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn a_saved_reply_is_stored_sealed_and_replays() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let Some(user) = some_user(&txn).await else { return };
        let reply = br#"{"name":"Test Person"}"#;
        for (key, body) in [("idem-test-kept", reply.to_vec()), ("idem-test-big", vec![b'x'; MAX_STORED + 1])] {
            assert!(matches!(claim(&txn, user, key, "POST", "/api/test").await.unwrap(), Claim::First));
            let kept = seal_reply(&body);
            let content_type = (!kept.is_empty()).then(|| "application/json".to_string());
            save(&txn, user, key, 201, content_type.clone(), kept).await.unwrap();
            let stored: Vec<u8> = txn
                .query_one(stmt("SELECT body FROM idempotency_keys WHERE user_id = $1 AND key = $2", vec![user.into(), key.into()]))
                .await
                .unwrap()
                .unwrap()
                .try_get("", "body")
                .unwrap();
            assert!(!String::from_utf8_lossy(&stored).contains("Test Person"));
            let Claim::Done(status, ct, kept) = claim(&txn, user, key, "POST", "/api/test").await.unwrap() else { panic!("{key}: not done") };
            assert_eq!((status, ct), (201, content_type));
            let expected = if body.len() > MAX_STORED { Vec::new() } else { body };
            assert_eq!(open_reply(kept), Some(expected), "{key}");
        }
        txn.rollback().await.unwrap();
    }
}
