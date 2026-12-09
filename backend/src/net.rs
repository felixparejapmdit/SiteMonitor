//! Where a request really comes from, the security headers on every reply,
//! and the check that a browser's writes come from this site's own pages.
//!
//! Behind DSM's HTTPS reverse proxy the TCP peer is the proxy, so its
//! `X-Forwarded-For` / `X-Forwarded-Proto` are believed, but only from a
//! trusted proxy: anyone can send those headers.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::extract::{ConnectInfo, Request};
use axum::http::{header, HeaderMap, HeaderValue, Method};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::error::AppError;

/// The person's address and whether they reached us over HTTPS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Client {
    pub ip: IpAddr,
    pub https: bool,
}

/// `SITEMONITOR_TRUSTED_PROXIES`: comma-separated addresses or CIDR ranges.
fn trusted(ip: IpAddr) -> bool {
    trusted_by(std::env::var("SITEMONITOR_TRUSTED_PROXIES").ok().as_deref(), ip)
}

/// Unset or empty: loopback only (a proxy on this machine), never the LAN or a
/// container network. The Docker template names its bridge range itself.
fn trusted_by(list: Option<&str>, ip: IpAddr) -> bool {
    match list.map(str::trim).filter(|l| !l.is_empty()) {
        Some(list) => list.split(',').any(|r| in_range(ip, r.trim())),
        None => ip.to_canonical().is_loopback(),
    }
}

fn in_range(ip: IpAddr, range: &str) -> bool {
    let (net, bits) = range.split_once('/').unwrap_or((range, ""));
    let Ok(net) = net.parse::<IpAddr>() else { return false };
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        v4 => v4,
    };
    match (ip, net) {
        (IpAddr::V4(a), IpAddr::V4(b)) => {
            let n = bits.parse::<u32>().unwrap_or(32).min(32);
            let mask = u32::MAX.checked_shl(32 - n).unwrap_or(0);
            u32::from(a) & mask == u32::from(b) & mask
        }
        (IpAddr::V6(a), IpAddr::V6(b)) => {
            let n = bits.parse::<u32>().unwrap_or(128).min(128);
            let mask = u128::MAX.checked_shl(128 - n).unwrap_or(0);
            u128::from(a) & mask == u128::from(b) & mask
        }
        _ => false,
    }
}

pub fn client(peer: IpAddr, headers: &HeaderMap) -> Client {
    if !trusted(peer) {
        return Client { ip: peer, https: false };
    }
    let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    // The proxy appends the address it saw, so the last entry is the one it vouches for.
    let ip = text("x-forwarded-for").and_then(|v| v.rsplit(',').next()).and_then(|v| v.trim().parse().ok()).unwrap_or(peer);
    let https = text("x-forwarded-proto").and_then(|v| v.split(',').next()).is_some_and(|p| p.trim().eq_ignore_ascii_case("https"));
    Client { ip, https }
}

/// Inline scripts and `eval` are still needed (the boot scripts in index.html,
/// the print pages' inline scripts and handlers, Dioxus `document::eval`);
/// everything else, live updates included, is same-origin only.
const CSP: &str = "default-src 'self'; script-src 'self' 'unsafe-inline' 'unsafe-eval' 'wasm-unsafe-eval'; \
    style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self'; \
    worker-src 'self' blob:; manifest-src 'self'; frame-src 'self' blob:; object-src 'none'; base-uri 'self'; \
    form-action 'self'; frame-ancestors 'self'";

/// Records the [`Client`] for handlers, refuses other sites' writes and adds
/// the security headers.
pub async fn layer(mut req: Request, next: Next) -> Response {
    let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip()).unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    let client = client(peer, req.headers());
    let api = req.uri().path().starts_with("/api/");
    let mut res = if cross_site_write(req.method(), req.headers()) {
        AppError::forbidden("Changes can only be made from this site's own pages.").into_response()
    } else {
        req.extensions_mut().insert(client);
        next.run(req).await
    };
    harden(res.headers_mut(), client.https, api);
    res
}

/// A write sent by another site's page (CSRF): its `Origin` names another site,
/// or the browser says it is cross-site. Requests with neither (curl, scripts,
/// API clients) aren't another site's page.
fn cross_site_write(method: &Method, headers: &HeaderMap) -> bool {
    !method.is_safe()
        && (!same_origin(headers) || headers.get("sec-fetch-site").is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"cross-site")))
}

/// The security headers on every reply. API replies are never stored unless
/// the route says otherwise; over HTTPS come HSTS and Secure cookies.
fn harden(h: &mut HeaderMap, https: bool, api: bool) {
    for (name, value) in [
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "SAMEORIGIN"),
        ("referrer-policy", "same-origin"),
        ("content-security-policy", CSP),
    ] {
        h.entry(name).or_insert(HeaderValue::from_static(value));
    }
    if api {
        h.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    }
    if https {
        h.insert(header::STRICT_TRANSPORT_SECURITY, HeaderValue::from_static("max-age=15552000"));
        // Cookies set over HTTPS are never sent back over plain HTTP.
        let cookies: Vec<HeaderValue> = h.get_all(header::SET_COOKIE).iter().cloned().collect();
        if !cookies.is_empty() {
            h.remove(header::SET_COOKIE);
            for c in cookies {
                let secured = match c.to_str() {
                    Ok(s) if !s.to_ascii_lowercase().contains("; secure") => HeaderValue::from_str(&format!("{s}; Secure")).unwrap_or(c),
                    _ => c,
                };
                h.append(header::SET_COOKIE, secured);
            }
        }
    }
}

/// A browser's request must come from this site's own pages: `Origin` names
/// the Host it was sent to (or `SITEMONITOR_ALLOWED_ORIGINS`). No `Origin`: not
/// a browser's cross-site request.
pub fn same_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return true; // not a browser
    };
    let host = origin.split_once("://").map_or(origin, |(_, rest)| rest).trim_end_matches('/');
    let named = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).is_some_and(|v| v.split(',').any(|h| h.trim().eq_ignore_ascii_case(host)));
    named("host")
        || named("x-forwarded-host")
        || std::env::var("SITEMONITOR_ALLOWED_ORIGINS")
            .is_ok_and(|l| l.split(',').map(|o| o.trim().trim_end_matches('/')).any(|o| !o.is_empty() && o.eq_ignore_ascii_case(origin)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(*k, v.parse().unwrap());
        }
        h
    }

    #[test]
    fn forwarded_headers_count_only_from_a_trusted_proxy() {
        let spoof = headers(&[("x-forwarded-proto", "https"), ("x-forwarded-for", "1.2.3.4")]);
        let lan: IpAddr = "10.45.1.20".parse().unwrap();
        assert_eq!(client(lan, &spoof), Client { ip: lan, https: false });
        let local: IpAddr = "127.0.0.1".parse().unwrap();
        assert_eq!(client(local, &spoof), Client { ip: "1.2.3.4".parse().unwrap(), https: true });
        assert!(!client(IpAddr::V4(Ipv4Addr::UNSPECIFIED), &spoof).https);
        // Unset or empty: loopback only, not Docker's bridge range nor the LAN.
        let bridge: IpAddr = "172.18.0.1".parse().unwrap();
        for unset in [None, Some(""), Some("  ")] {
            for l in ["127.0.0.1", "::1", "::ffff:127.0.0.1"] {
                assert!(trusted_by(unset, l.parse().unwrap()), "{unset:?} {l}");
            }
            assert!(!trusted_by(unset, bridge) && !trusted_by(unset, lan), "{unset:?}");
        }
        // The Docker template's setting.
        let compose = Some("127.0.0.0/8, 172.16.0.0/12");
        assert!(trusted_by(compose, bridge) && trusted_by(compose, local) && !trusted_by(compose, lan));
        assert!(!trusted_by(Some("172.16.0.0/12"), local), "a list replaces the default");
        assert!(in_range("::ffff:172.20.0.5".parse().unwrap(), "172.16.0.0/12"));
        assert!(!in_range("172.32.0.1".parse().unwrap(), "172.16.0.0/12"));
    }

    #[test]
    fn websocket_origin_must_match_the_host() {
        assert!(same_origin(&headers(&[("host", "localhost:8737")])));
        assert!(same_origin(&headers(&[("host", "localhost:8737"), ("origin", "http://localhost:8737")])));
        assert!(same_origin(&headers(&[("host", "10.45.1.3:8737"), ("x-forwarded-host", "sm.example.lan"), ("origin", "https://sm.example.lan")])));
        assert!(!same_origin(&headers(&[("host", "localhost:8737"), ("origin", "https://evil.example")])));
    }

    #[test]
    fn writes_from_another_sites_page_are_refused() {
        const HERE: (&str, &str) = ("host", "localhost:8737");
        // Not a browser (curl, scripts, the e2e suite's API calls), or this site's own page.
        assert!(!cross_site_write(&Method::POST, &headers(&[HERE])));
        assert!(!cross_site_write(&Method::POST, &headers(&[HERE, ("origin", "http://localhost:8737"), ("sec-fetch-site", "same-origin")])));
        // Another site, another app on the same NAS (another port), or a sandboxed page.
        for origin in ["http://evil.example", "http://localhost:5000", "null"] {
            for m in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
                assert!(cross_site_write(&m, &headers(&[HERE, ("origin", origin)])), "{m} from {origin}");
            }
        }
        // The browser's own word, even without Origin.
        assert!(cross_site_write(&Method::POST, &headers(&[HERE, ("sec-fetch-site", "cross-site")])));
        // Reading is never refused here.
        assert!(!cross_site_write(&Method::GET, &headers(&[HERE, ("origin", "http://evil.example"), ("sec-fetch-site", "cross-site")])));
    }

    #[test]
    fn replies_carry_the_security_headers_and_https_adds_hsts_and_secure_cookies() {
        let reply = || {
            let mut h = HeaderMap::new();
            h.insert(header::SET_COOKIE, HeaderValue::from_static("sm_session=abc; Path=/; HttpOnly; SameSite=Lax; Max-Age=60"));
            h
        };
        let local: IpAddr = "127.0.0.1".parse().unwrap();
        let says_https = headers(&[("x-forwarded-proto", "https")]);
        // Plain HTTP, or HTTPS claimed by someone who isn't a trusted proxy.
        for c in [client(local, &HeaderMap::new()), client("10.45.1.20".parse().unwrap(), &says_https)] {
            let mut h = reply();
            harden(&mut h, c.https, true);
            assert_eq!(h["x-content-type-options"], "nosniff");
            assert_eq!(h["x-frame-options"], "SAMEORIGIN");
            let csp = h["content-security-policy"].to_str().unwrap();
            assert!(csp.contains("default-src 'self'") && csp.contains("connect-src 'self';") && csp.contains("frame-ancestors 'self'"));
            assert!(!csp.contains("ws:"), "live updates go to this site only");
            assert_eq!(h[header::CACHE_CONTROL], "no-store");
            assert!(!h.contains_key(header::STRICT_TRANSPORT_SECURITY));
            assert!(!h[header::SET_COOKIE].to_str().unwrap().contains("Secure"));
        }
        // HTTPS through a trusted proxy.
        let mut h = reply();
        harden(&mut h, client(local, &says_https).https, true);
        assert!(h.contains_key(header::STRICT_TRANSPORT_SECURITY));
        assert!(h[header::SET_COOKIE].to_str().unwrap().ends_with("; Secure"));
        // A route's own caching stays (worker photos); replies outside /api get none from here.
        let mut h = headers(&[("cache-control", "private, max-age=300")]);
        harden(&mut h, false, true);
        assert_eq!(h[header::CACHE_CONTROL], "private, max-age=300");
        let mut h = HeaderMap::new();
        harden(&mut h, false, false);
        assert!(!h.contains_key(header::CACHE_CONTROL) && h.contains_key("content-security-policy"));
    }
}
