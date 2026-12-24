//! The panel's admin password and the browser's session. Ported from the earlier project's
//! `token.go` and `session.go`.
//!
//! The password is a random UUID made once and shown once: its 122 random bits are too many to
//! guess, so no lockout is needed, and the database keeps only its SHA-256, so a copy of the
//! database grants nothing. The browser keeps it in a cookie that page scripts cannot read
//! (HttpOnly) and that other sites' requests do not carry (SameSite=Lax). The panel checks it at
//! every request, so a new password signs every browser out. The panel always asks for it,
//! whichever way a request arrived: on one machine every Minecraft server can reach loopback.

use crate::db::{self, keys};
use anyhow::Result;
use axum::http::{HeaderMap, Method};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use uuid::Uuid;

pub fn cookie_name() -> String {
    format!("{}-session", messages::NAME)
}

/// A new random token: the admin password, a node's token, or a bridge's token.
pub fn new_token() -> String {
    Uuid::new_v4().to_string()
}

/// All the database keeps of a token. Parsing first lets a token pasted in capitals still match.
pub fn token_hash(token: &str) -> Option<String> {
    let u = Uuid::parse_str(token.trim()).ok()?;
    Some(hex::encode(Sha256::digest(u.to_string().as_bytes())))
}

/// Makes the admin password at the first start, and returns it only when it made one, so it is
/// shown just once.
pub async fn ensure_password(pool: &PgPool) -> Result<Option<String>> {
    if db::setting(pool, keys::ADMIN_HASH).await?.is_some() {
        return Ok(None);
    }
    Ok(Some(reset_password(pool).await?))
}

/// Replaces the admin password. A running core reads the hash at every request, so the old one
/// stops working at once.
pub async fn reset_password(pool: &PgPool) -> Result<String> {
    let token = new_token();
    db::set_setting(pool, keys::ADMIN_HASH, &token_hash(&token).expect("a fresh UUID")).await?;
    Ok(token)
}

pub async fn is_admin(pool: &PgPool, password: &str) -> Result<bool> {
    let Some(hash) = token_hash(password) else {
        return Ok(false);
    };
    Ok(db::setting(pool, keys::ADMIN_HASH).await?.is_some_and(|h| h == hash))
}

/// The password a request carries: the session cookie, or an Authorization header for scripts.
pub fn presented(headers: &HeaderMap) -> Option<String> {
    if let Some(v) = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    {
        return Some(v.trim().to_string());
    }
    let name = cookie_name();
    headers
        .get_all("cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|pair| {
            let (k, v) = pair.trim().split_once('=')?;
            (k == name).then(|| v.to_string())
        })
}

/// A write is refused when another origin's page sent it. Browsers say where a request comes
/// from in Sec-Fetch-Site, or at least in Origin; a script without either is let through, since
/// it still needs the password.
pub fn same_origin(method: &Method, headers: &HeaderMap) -> bool {
    if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return true;
    }
    if let Some(site) = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) {
        return site == "same-origin" || site == "none";
    }
    match (
        headers.get("origin").and_then(|v| v.to_str().ok()),
        headers.get("host").and_then(|v| v.to_str().ok()),
    ) {
        (Some(origin), Some(host)) => origin.split_once("://").is_some_and(|(_, h)| h == host),
        (Some(_), None) => false,
        (None, _) => true,
    }
}

/// The session cookie. Behind TLS, which the core learns from Cloudflare's X-Forwarded-Proto,
/// the cookie never travels over plain HTTP.
pub fn session_cookie(password: &str, headers: &HeaderMap) -> String {
    let secure = headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()) == Some("https");
    format!(
        "{}={password}; Path=/; HttpOnly; SameSite=Lax{}",
        cookie_name(),
        if secure { "; Secure" } else { "" }
    )
}

pub fn clear_cookie() -> String {
    format!("{}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax", cookie_name())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn hashes_ignore_case() {
        let t = new_token();
        assert_eq!(token_hash(&t), token_hash(&t.to_uppercase()));
        assert_eq!(token_hash("not a uuid"), None);
    }

    #[test]
    fn finds_the_password() {
        let mut h = HeaderMap::new();
        h.insert(
            "cookie",
            HeaderValue::from_str(&format!("a=b; {}=secret; c=d", cookie_name())).unwrap(),
        );
        assert_eq!(presented(&h).as_deref(), Some("secret"));
        h.insert("authorization", HeaderValue::from_static("Bearer other"));
        assert_eq!(presented(&h).as_deref(), Some("other"));
    }

    #[test]
    fn refuses_writes_from_other_sites() {
        let mut h = HeaderMap::new();
        assert!(same_origin(&Method::POST, &h), "a script without browser headers");
        h.insert("sec-fetch-site", HeaderValue::from_static("cross-site"));
        assert!(!same_origin(&Method::POST, &h));
        assert!(same_origin(&Method::GET, &h));
        let mut h = HeaderMap::new();
        h.insert("host", HeaderValue::from_static("panel.example.net"));
        h.insert("origin", HeaderValue::from_static("https://panel.example.net"));
        assert!(same_origin(&Method::POST, &h));
        h.insert("origin", HeaderValue::from_static("https://evil.example"));
        assert!(!same_origin(&Method::POST, &h));
    }
}
