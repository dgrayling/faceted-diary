pub mod api;
pub mod auth;
pub mod db;

use std::sync::Arc;

use axum::{
    body::Body,
    http::{header, StatusCode, Uri},
    middleware,
    response::{IntoResponse, Response},
    Router,
};
use rust_embed::RustEmbed;
use tokio::sync::Mutex;

#[derive(Clone)]
pub struct AppState {
    pub db: Arc<Mutex<db::Db>>,
    pub limiter: Arc<std::sync::Mutex<auth::Limiter>>,
}

#[derive(RustEmbed)]
#[folder = "../frontend/dist"]
#[allow_missing = true]
struct Assets;

/// Build the full app: JSON API under /api, embedded frontend everywhere else.
pub fn app(db: db::Db) -> Router {
    let state = AppState {
        db: Arc::new(Mutex::new(db)),
        limiter: Default::default(),
    };
    let data = api::router().route_layer(middleware::from_fn_with_state(
        state.clone(),
        auth::require_session,
    ));
    Router::new()
        .nest("/api", data.merge(auth::router()))
        .fallback(static_handler)
        .with_state(state)
}

async fn static_handler(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let (file, path) = match Assets::get(path) {
        Some(f) if !path.is_empty() => (f, path),
        // SPA fallback
        _ => match Assets::get("index.html") {
            Some(f) => (f, "index.html"),
            None => return (StatusCode::NOT_FOUND, "frontend not built").into_response(),
        },
    };
    let cache = if path == "index.html" {
        "no-cache"
    } else {
        // trunk hashes asset filenames
        "public, max-age=31536000, immutable"
    };
    Response::builder()
        .header(header::CONTENT_TYPE, file.metadata.mimetype())
        .header(header::CACHE_CONTROL, cache)
        .body(Body::from(file.data.into_owned()))
        .unwrap()
}
