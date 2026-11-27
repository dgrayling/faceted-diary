//! Single-user password login with server-side sessions.
//!
//! - The password is stored only as an argon2 hash (`settings.password_hash`).
//! - A successful login sets a random 256-bit session token in an HttpOnly, Secure,
//!   SameSite=Strict cookie. Only its SHA-256 is stored in the database.
//! - Failed attempts are rate-limited per client IP (5 per 15 minutes).
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{
    extract::{Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::{db::Db, AppState};

pub const COOKIE: &str = "diary_session";
const PASSWORD_KEY: &str = "password_hash";
const SESSION_DAYS: i64 = 90;
const MAX_FAILURES: usize = 5;
const FAILURE_WINDOW: Duration = Duration::from_secs(15 * 60);

/// Failed login attempts per client IP.
#[derive(Default)]
pub struct Limiter(HashMap<String, Vec<Instant>>);

impl Limiter {
    fn prune(&mut self, ip: &str) -> usize {
        let now = Instant::now();
        let v = self.0.entry(ip.to_string()).or_default();
        v.retain(|t| now.duration_since(*t) < FAILURE_WINDOW);
        v.len()
    }
    fn blocked(&mut self, ip: &str) -> bool {
        self.prune(ip) >= MAX_FAILURES
    }
    fn fail(&mut self, ip: &str) {
        self.prune(ip);
        self.0.entry(ip.to_string()).or_default().push(Instant::now());
    }
    fn clear(&mut self, ip: &str) {
        self.0.remove(ip);
    }
}

pub fn hash_password(password: &str) -> anyhow::Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| anyhow::anyhow!("hashing failed: {e}"))
}

fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash)
        .map(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
        .unwrap_or(false)
}

/// Set (or replace) the login password and sign out every existing session.
pub fn set_password(db: &Db, password: &str) -> anyhow::Result<()> {
    db.set_setting(PASSWORD_KEY, &hash_password(password)?)?;
    db.delete_all_sessions()?;
    Ok(())
}

fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn session_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE)
        .map(|(_, v)| v.to_string())
}

/// Caddy is the only thing that can reach us (we bind to localhost), so trust its header.
fn client_ip(headers: &HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "local".into())
}

fn cookie(value: &str, max_age: i64) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "{COOKIE}={value}; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age={max_age}"
    ))
    .unwrap()
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/login", post(login))
        .route("/logout", post(logout))
        .route("/session", get(session))
}

#[derive(Deserialize)]
struct Login {
    password: String,
}

async fn login(State(s): State<AppState>, headers: HeaderMap, Json(l): Json<Login>) -> Response {
    let ip = client_ip(&headers);
    if s.limiter.lock().unwrap().blocked(&ip) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            "Too many failed attempts. Try again in 15 minutes.",
        )
            .into_response();
    }

    let hash = match s.db.lock().await.get_setting(PASSWORD_KEY) {
        Ok(Some(h)) => h,
        Ok(None) => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                "No password set yet. Run `diary set-password` on the server.",
            )
                .into_response()
        }
        Err(e) => {
            tracing::error!("reading password hash: {e:#}");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };

    let ok = tokio::task::spawn_blocking(move || verify_password(&l.password, &hash))
        .await
        .unwrap_or(false);

    if !ok {
        s.limiter.lock().unwrap().fail(&ip);
        tracing::warn!("failed login from {ip}");
        tokio::time::sleep(Duration::from_millis(500)).await;
        return (StatusCode::UNAUTHORIZED, "Wrong password.").into_response();
    }
    s.limiter.lock().unwrap().clear(&ip);

    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw).expect("OS RNG");
    let token = hex::encode(raw);
    let expires = chrono::Utc::now().timestamp() + SESSION_DAYS * 86_400;
    if let Err(e) = s.db.lock().await.create_session(&token_hash(&token), expires) {
        tracing::error!("creating session: {e:#}");
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    tracing::info!("login from {ip}");
    let mut res = StatusCode::NO_CONTENT.into_response();
    res.headers_mut()
        .insert(header::SET_COOKIE, cookie(&token, SESSION_DAYS * 86_400));
    res
}

async fn logout(State(s): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(t) = session_token(&headers) {
        let _ = s.db.lock().await.delete_session(&token_hash(&t));
    }
    let mut res = StatusCode::NO_CONTENT.into_response();
    res.headers_mut().insert(header::SET_COOKIE, cookie("", 0));
    res
}

async fn is_authed(s: &AppState, headers: &HeaderMap) -> bool {
    match session_token(headers) {
        Some(t) => s.db.lock().await.session_valid(&token_hash(&t)).unwrap_or(false),
        None => false,
    }
}

async fn session(State(s): State<AppState>, headers: HeaderMap) -> StatusCode {
    if is_authed(&s, &headers).await {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::UNAUTHORIZED
    }
}

/// Middleware guarding every data route.
pub async fn require_session(State(s): State<AppState>, req: Request, next: Next) -> Response {
    if is_authed(&s, req.headers()).await {
        next.run(req).await
    } else {
        (StatusCode::UNAUTHORIZED, "Not logged in.").into_response()
    }
}
