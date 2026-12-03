//! Thin typed wrappers around the diary JSON API.
use gloo_net::http::{Request, RequestBuilder, Response};
use serde::{de::DeserializeOwned, Serialize};
use shared::{Body, Column, NewColumn, NewTodo, Note, Order, Post, Todo, UpdateColumn, UpdateTodo};

pub type ApiResult<T> = Result<T, String>;

/// Error value returned when the session is missing or expired.
pub const UNAUTHORIZED: &str = "unauthorized";

async fn check(res: Result<Response, gloo_net::Error>) -> ApiResult<Response> {
    let res = res.map_err(|e| format!("network error: {e}"))?;
    if res.ok() {
        Ok(res)
    } else if res.status() == 401 {
        Err(UNAUTHORIZED.into())
    } else {
        let text = res.text().await.unwrap_or_default();
        Err(format!("{} {}", res.status(), text))
    }
}

async fn json<T: DeserializeOwned>(req: RequestBuilder) -> ApiResult<T> {
    check(req.send().await).await?.json().await.map_err(|e| e.to_string())
}

async fn json_body<B: Serialize, T: DeserializeOwned>(req: RequestBuilder, body: &B) -> ApiResult<T> {
    let req = req.json(body).map_err(|e| e.to_string())?;
    check(req.send().await).await?.json().await.map_err(|e| e.to_string())
}

async fn delete(url: &str) -> ApiResult<()> {
    check(Request::delete(url).send().await).await.map(|_| ())
}

/// Save the new order of one list.
async fn put_order(url: &str, ids: Vec<i64>) -> ApiResult<()> {
    let req = Request::put(url).json(&Order { ids }).map_err(|e| e.to_string())?;
    check(req.send().await).await.map(|_| ())
}

pub async fn order_columns(ids: Vec<i64>) -> ApiResult<()> {
    put_order("/api/columns/order", ids).await
}
/// Order a column's posts; posts from other columns in `ids` move into it.
pub async fn order_posts(column_id: i64, ids: Vec<i64>) -> ApiResult<()> {
    put_order(&format!("/api/columns/{column_id}/posts/order"), ids).await
}
pub async fn order_notes(ids: Vec<i64>) -> ApiResult<()> {
    put_order("/api/notes/order", ids).await
}
pub async fn order_todos(ids: Vec<i64>) -> ApiResult<()> {
    put_order("/api/todos/order", ids).await
}

pub async fn list_columns() -> ApiResult<Vec<Column>> {
    json(Request::get("/api/columns")).await
}
pub async fn create_column(title: String) -> ApiResult<Column> {
    json_body(Request::post("/api/columns"), &NewColumn { title }).await
}
pub async fn update_column(id: i64, u: UpdateColumn) -> ApiResult<Column> {
    json_body(Request::patch(&format!("/api/columns/{id}")), &u).await
}
pub async fn delete_column(id: i64) -> ApiResult<()> {
    delete(&format!("/api/columns/{id}")).await
}

pub async fn list_posts(column_id: i64) -> ApiResult<Vec<Post>> {
    json(Request::get(&format!("/api/columns/{column_id}/posts"))).await
}
pub async fn create_post(column_id: i64, body: String) -> ApiResult<Post> {
    json_body(Request::post(&format!("/api/columns/{column_id}/posts")), &Body { body }).await
}
pub async fn update_post(id: i64, body: String) -> ApiResult<Post> {
    json_body(Request::patch(&format!("/api/posts/{id}")), &Body { body }).await
}
pub async fn delete_post(id: i64) -> ApiResult<()> {
    delete(&format!("/api/posts/{id}")).await
}

pub async fn list_notes() -> ApiResult<Vec<Note>> {
    json(Request::get("/api/notes")).await
}
pub async fn create_note(body: String) -> ApiResult<Note> {
    json_body(Request::post("/api/notes"), &Body { body }).await
}
pub async fn update_note(id: i64, body: String) -> ApiResult<Note> {
    json_body(Request::patch(&format!("/api/notes/{id}")), &Body { body }).await
}
pub async fn delete_note(id: i64) -> ApiResult<()> {
    delete(&format!("/api/notes/{id}")).await
}

pub async fn list_todos() -> ApiResult<Vec<Todo>> {
    json(Request::get("/api/todos")).await
}
pub async fn create_todo(t: NewTodo) -> ApiResult<Todo> {
    json_body(Request::post("/api/todos"), &t).await
}
pub async fn update_todo(id: i64, u: UpdateTodo) -> ApiResult<Todo> {
    json_body(Request::patch(&format!("/api/todos/{id}")), &u).await
}
pub async fn delete_todo(id: i64) -> ApiResult<()> {
    delete(&format!("/api/todos/{id}")).await
}

pub async fn session() -> ApiResult<()> {
    check(Request::get("/api/session").send().await).await.map(|_| ())
}
pub async fn login(password: String) -> ApiResult<()> {
    #[derive(Serialize)]
    struct Login {
        password: String,
    }
    let req = Request::post("/api/login")
        .json(&Login { password })
        .map_err(|e| e.to_string())?;
    let res = req.send().await.map_err(|e| format!("network error: {e}"))?;
    if res.ok() {
        Ok(())
    } else {
        Err(res.text().await.unwrap_or_else(|_| "Login failed".into()))
    }
}
pub async fn logout() -> ApiResult<()> {
    check(Request::post("/api/logout").send().await).await.map(|_| ())
}
