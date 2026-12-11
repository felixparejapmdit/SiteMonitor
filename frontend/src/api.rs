//! Thin HTTP client for the Axum API (same origin).

use std::cell::RefCell;

use futures::future::{select, Either};
use gloo_net::http::{Method, RequestBuilder};
use gloo_timers::future::TimeoutFuture;
use serde::de::DeserializeOwned;
use serde::Serialize;
use shared::api::ApiError;

thread_local! {
    static ON_SIGNED_OUT: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Called whenever the server says the session has ended (HTTP 401), so the
/// app can show the sign-in page. Requests ride on the HttpOnly session cookie.
pub fn on_signed_out(f: impl Fn() + 'static) {
    ON_SIGNED_OUT.with(|c| *c.borrow_mut() = Some(Box::new(f)));
}

/// Requests give up after this long and are treated as "no signal".
const TIMEOUT_MS: u32 = 15_000;

#[derive(Debug, Clone, PartialEq)]
pub enum ApiFail {
    /// No connection, or it timed out (eligible for the offline queue).
    Network,
    /// The server answered with an error message.
    Server(u16, String),
}

impl ApiFail {
    pub fn message(&self) -> String {
        match self {
            // Online but no answer means the SiteMonitor server is down or restarting, not the person's signal.
            ApiFail::Network if crate::util::navigator_online() => {
                "Can't reach the Service 5 Management server right now. Nothing was saved. Please try again in a minute.".into()
            }
            ApiFail::Network => "No connection right now. Please try again when you have signal.".into(),
            ApiFail::Server(_, m) => m.clone(),
        }
    }
}

/// Sends a request and returns the raw JSON body text.
pub async fn send_raw(method: &str, path: &str, body: Option<&serde_json::Value>) -> Result<String, ApiFail> {
    send_keyed(method, path, body, None).await
}

/// `send_raw` with an idempotency key: the server saves the write once,
/// however often it is sent (a reply lost to a timeout, then a replay).
pub async fn send_keyed(method: &str, path: &str, body: Option<&serde_json::Value>, key: Option<&str>) -> Result<String, ApiFail> {
    let method = match method {
        "POST" => Method::POST,
        "PUT" => Method::PUT,
        "PATCH" => Method::PATCH,
        "DELETE" => Method::DELETE,
        _ => Method::GET,
    };
    let mut builder = RequestBuilder::new(&format!("/api{path}")).method(method).header("x-client-id", client_id());
    if let Some(key) = key {
        builder = builder.header("x-idempotency-key", key);
    }
    let request = match body {
        Some(b) => builder.json(b).map_err(|_| ApiFail::Server(0, "Could not prepare the request.".into()))?,
        None => builder.build().map_err(|_| ApiFail::Server(0, "Could not prepare the request.".into()))?,
    };
    // Big map pictures are uploaded and cut into zoom tiles in one request; clearing or
    // reloading the estate first writes a safety copy of the whole installation.
    let long = (path.starts_with("/estate/base-maps") && !path.ends_with("/activate")) || matches!(path, "/settings/clear-data" | "/settings/sample-data");
    let limit = if long { 300_000 } else { TIMEOUT_MS };
    deliver(path, request, limit).await
}

/// This tab's id, sent with every request; live updates naming it are this
/// tab's own changes echoing back, and are skipped.
pub fn client_id() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| format!("tab-{:x}{:08x}", js_sys::Date::now() as u64, (js_sys::Math::random() * 4_294_967_295.0) as u64))
}

/// A fresh key for one write (see [`send_keyed`]).
pub fn new_request_key() -> String {
    format!("{}-{:x}-{:08x}", client_id(), js_sys::Date::now() as u64, (js_sys::Math::random() * 4_294_967_295.0) as u64)
}

/// POSTs a chosen file as the raw request body (big backups: no base64, no JSON).
/// The passphrase header for encrypted backups (hex keeps any character safe in a header).
pub fn passphrase_header(pass: &str) -> Vec<(&'static str, String)> {
    if pass.is_empty() { vec![] } else { vec![("x-backup-passphrase", pass.bytes().map(|b| format!("{b:02x}")).collect())] }
}

/// A request with extra headers and no body (e.g. an encrypted backup download).
pub async fn send_with(method: &str, path: &str, headers: &[(&str, String)]) -> Result<String, ApiFail> {
    let mut builder = RequestBuilder::new(&format!("/api{path}")).method(if method == "POST" { Method::POST } else { Method::GET });
    for (k, v) in headers {
        builder = builder.header(k, v);
    }
    let request = builder.build().map_err(|_| ApiFail::Server(0, "Could not prepare the request.".into()))?;
    deliver(path, request, 600_000).await
}

pub async fn upload(path: &str, file: &web_sys::File, headers: &[(&str, String)]) -> Result<String, ApiFail> {
    let mut builder = RequestBuilder::new(&format!("/api{path}")).method(Method::POST).header("content-type", "application/octet-stream");
    for (k, v) in headers {
        builder = builder.header(k, v);
    }
    let request = builder
        .body(wasm_bindgen::JsValue::from(file.clone()))
        .map_err(|_| ApiFail::Server(0, "Could not prepare the upload.".into()))?;
    deliver(path, request, 600_000).await
}

async fn deliver(path: &str, request: gloo_net::http::Request, limit: u32) -> Result<String, ApiFail> {
    let send = Box::pin(request.send());
    let timeout = Box::pin(TimeoutFuture::new(limit));
    let response = match select(send, timeout).await {
        Either::Left((Ok(r), _)) => r,
        Either::Left((Err(_), _)) | Either::Right(_) => return Err(ApiFail::Network),
    };
    let status = response.status();
    let text = response.text().await.map_err(|_| ApiFail::Network)?;
    if response.ok() {
        Ok(text)
    } else if status == 401 && !path.starts_with("/auth/") {
        ON_SIGNED_OUT.with(|c| {
            if let Some(f) = c.borrow().as_ref() {
                f()
            }
        });
        Err(ApiFail::Server(401, "Your session has ended. Please sign in again.".into()))
    } else if status == 502 || status == 503 || status == 504 {
        Err(ApiFail::Network)
    } else {
        let message = serde_json::from_str::<ApiError>(&text)
            .map(|e| e.message)
            .unwrap_or_else(|_| "Something went wrong. Please try again.".into());
        Err(ApiFail::Server(status, message))
    }
}

fn parse<T: DeserializeOwned>(text: &str) -> Result<T, ApiFail> {
    serde_json::from_str(text).map_err(|e| ApiFail::Server(0, format!("Unexpected reply from the server ({e}).")))
}

pub async fn get<T: DeserializeOwned>(path: &str) -> Result<T, ApiFail> {
    parse(&send_raw("GET", path, None).await?)
}

pub async fn post<B: Serialize, T: DeserializeOwned>(path: &str, body: &B) -> Result<T, ApiFail> {
    let value = serde_json::to_value(body).unwrap_or(serde_json::Value::Null);
    parse(&send_raw("POST", path, Some(&value)).await?)
}

pub async fn patch<B: Serialize, T: DeserializeOwned>(path: &str, body: &B) -> Result<T, ApiFail> {
    let value = serde_json::to_value(body).unwrap_or(serde_json::Value::Null);
    parse(&send_raw("PATCH", path, Some(&value)).await?)
}

pub async fn put<B: Serialize, T: DeserializeOwned>(path: &str, body: &B) -> Result<T, ApiFail> {
    let value = serde_json::to_value(body).unwrap_or(serde_json::Value::Null);
    parse(&send_raw("PUT", path, Some(&value)).await?)
}
