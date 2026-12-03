use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, patch, put},
    Json, Router,
};
use shared::{Body, NewColumn, NewTodo, Order, UpdateColumn, UpdateTodo};

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/columns", get(list_columns).post(create_column))
        .route("/columns/order", put(order_columns))
        .route("/columns/{id}", patch(update_column).delete(delete_column))
        .route("/columns/{id}/posts", get(list_posts).post(create_post))
        .route("/columns/{id}/posts/order", put(order_posts))
        .route("/posts/{id}", patch(update_post).delete(delete_post))
        .route("/notes", get(list_notes).post(create_note))
        .route("/notes/order", put(order_notes))
        .route("/notes/{id}", patch(update_note).delete(delete_note))
        .route("/todos", get(list_todos).post(create_todo))
        .route("/todos/order", put(order_todos))
        .route("/todos/{id}", patch(update_todo).delete(delete_todo))
}

pub enum ApiError {
    NotFound,
    BadRequest(&'static str),
    Internal(anyhow::Error),
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        ApiError::Internal(e)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match self {
            ApiError::NotFound => (StatusCode::NOT_FOUND, "not found").into_response(),
            ApiError::BadRequest(m) => (StatusCode::BAD_REQUEST, m).into_response(),
            ApiError::Internal(e) => {
                tracing::error!("internal error: {e:#}");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal error").into_response()
            }
        }
    }
}

type ApiResult<T> = Result<T, ApiError>;

fn non_empty(s: &str, what: &'static str) -> ApiResult<String> {
    let t = s.trim();
    if t.is_empty() {
        Err(ApiError::BadRequest(what))
    } else {
        Ok(t.to_string())
    }
}

fn found<T>(o: Option<T>) -> ApiResult<Json<T>> {
    o.map(Json).ok_or(ApiError::NotFound)
}

fn deleted(ok: bool) -> ApiResult<StatusCode> {
    if ok {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

// ---- columns ----

async fn list_columns(State(AppState { db, .. }): State<AppState>) -> ApiResult<impl IntoResponse> {
    Ok(Json(db.lock().await.list_columns()?))
}

async fn create_column(
    State(AppState { db, .. }): State<AppState>,
    Json(n): Json<NewColumn>,
) -> ApiResult<impl IntoResponse> {
    let title = non_empty(&n.title, "title must not be empty")?;
    Ok((StatusCode::CREATED, Json(db.lock().await.create_column(&title)?)))
}

async fn update_column(
    State(AppState { db, .. }): State<AppState>,
    Path(id): Path<i64>,
    Json(mut u): Json<UpdateColumn>,
) -> ApiResult<impl IntoResponse> {
    if let Some(t) = &u.title {
        u.title = Some(non_empty(t, "title must not be empty")?);
    }
    found(db.lock().await.update_column(id, &u)?)
}

async fn order_columns(State(AppState { db, .. }): State<AppState>, Json(o): Json<Order>) -> ApiResult<StatusCode> {
    db.lock().await.order_columns(&o.ids)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_column(State(AppState { db, .. }): State<AppState>, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    deleted(db.lock().await.delete_column(id)?)
}

// ---- posts ----

async fn list_posts(State(AppState { db, .. }): State<AppState>, Path(id): Path<i64>) -> ApiResult<impl IntoResponse> {
    let db = db.lock().await;
    if db.get_column(id)?.is_none() {
        return Err(ApiError::NotFound);
    }
    Ok(Json(db.list_posts(id)?))
}

async fn create_post(
    State(AppState { db, .. }): State<AppState>,
    Path(id): Path<i64>,
    Json(b): Json<Body>,
) -> ApiResult<impl IntoResponse> {
    let body = non_empty(&b.body, "post must not be empty")?;
    let db = db.lock().await;
    if db.get_column(id)?.is_none() {
        return Err(ApiError::NotFound);
    }
    Ok((StatusCode::CREATED, Json(db.create_post(id, &body)?)))
}

async fn update_post(
    State(AppState { db, .. }): State<AppState>,
    Path(id): Path<i64>,
    Json(b): Json<Body>,
) -> ApiResult<impl IntoResponse> {
    let body = non_empty(&b.body, "post must not be empty")?;
    found(db.lock().await.update_post(id, &body)?)
}

/// Reorder a column's posts. Ids from other columns are moved into this one.
async fn order_posts(
    State(AppState { db, .. }): State<AppState>,
    Path(id): Path<i64>,
    Json(o): Json<Order>,
) -> ApiResult<StatusCode> {
    let db = db.lock().await;
    if db.get_column(id)?.is_none() {
        return Err(ApiError::NotFound);
    }
    db.order_posts(id, &o.ids)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_post(State(AppState { db, .. }): State<AppState>, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    deleted(db.lock().await.delete_post(id)?)
}

// ---- notes ----

async fn list_notes(State(AppState { db, .. }): State<AppState>) -> ApiResult<impl IntoResponse> {
    Ok(Json(db.lock().await.list_notes()?))
}

async fn create_note(State(AppState { db, .. }): State<AppState>, Json(b): Json<Body>) -> ApiResult<impl IntoResponse> {
    let body = non_empty(&b.body, "note must not be empty")?;
    Ok((StatusCode::CREATED, Json(db.lock().await.create_note(&body)?)))
}

async fn update_note(
    State(AppState { db, .. }): State<AppState>,
    Path(id): Path<i64>,
    Json(b): Json<Body>,
) -> ApiResult<impl IntoResponse> {
    let body = non_empty(&b.body, "note must not be empty")?;
    found(db.lock().await.update_note(id, &body)?)
}

async fn order_notes(State(AppState { db, .. }): State<AppState>, Json(o): Json<Order>) -> ApiResult<StatusCode> {
    db.lock().await.order_notes(&o.ids)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_note(State(AppState { db, .. }): State<AppState>, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    deleted(db.lock().await.delete_note(id)?)
}

// ---- todos ----

/// Trim a deadline and check it is a real "YYYY-MM-DD" date. Empty stays empty (meaning "none").
fn clean_deadline(d: &str) -> ApiResult<String> {
    let d = d.trim();
    if !d.is_empty() && chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_err() {
        return Err(ApiError::BadRequest("deadline must be a date like 2026-12-31"));
    }
    Ok(d.to_string())
}

async fn list_todos(State(AppState { db, .. }): State<AppState>) -> ApiResult<impl IntoResponse> {
    Ok(Json(db.lock().await.list_todos()?))
}

async fn create_todo(
    State(AppState { db, .. }): State<AppState>,
    Json(mut n): Json<NewTodo>,
) -> ApiResult<impl IntoResponse> {
    n.title = non_empty(&n.title, "title must not be empty")?;
    n.deadline = match n.deadline.as_deref().map(clean_deadline).transpose()? {
        Some(d) if !d.is_empty() => Some(d),
        _ => None,
    };
    Ok((StatusCode::CREATED, Json(db.lock().await.create_todo(&n)?)))
}

async fn update_todo(
    State(AppState { db, .. }): State<AppState>,
    Path(id): Path<i64>,
    Json(mut u): Json<UpdateTodo>,
) -> ApiResult<impl IntoResponse> {
    if let Some(t) = &u.title {
        u.title = Some(non_empty(t, "title must not be empty")?);
    }
    if let Some(d) = &u.deadline {
        u.deadline = Some(clean_deadline(d)?);
    }
    if let Some(r) = &u.reason {
        u.reason = Some(r.trim().to_string());
    }
    found(db.lock().await.update_todo(id, &u)?)
}

async fn order_todos(State(AppState { db, .. }): State<AppState>, Json(o): Json<Order>) -> ApiResult<StatusCode> {
    db.lock().await.order_todos(&o.ids)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_todo(State(AppState { db, .. }): State<AppState>, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    deleted(db.lock().await.delete_todo(id)?)
}
