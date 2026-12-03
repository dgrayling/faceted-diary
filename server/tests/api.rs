use axum::{
    body::Body,
    http::{Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use server::{app, db::Db};
use tower::ServiceExt;

const PW: &str = "correct horse battery";

/// Raw request; returns status, Set-Cookie (if any) and JSON body.
async fn req(
    app: &Router,
    method: &str,
    uri: &str,
    body: Option<Value>,
    cookie: Option<&str>,
    ip: &str,
) -> (StatusCode, Option<String>, Value) {
    let mut r = Request::builder()
        .method(method)
        .uri(uri)
        .header("x-forwarded-for", ip);
    if let Some(c) = cookie {
        r = r.header("cookie", c);
    }
    let body = match body {
        Some(v) => {
            r = r.header("content-type", "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let res = app.clone().oneshot(r.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let set_cookie = res
        .headers()
        .get("set-cookie")
        .map(|v| v.to_str().unwrap().to_string());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, set_cookie, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn fresh_app() -> Router {
    let db = Db::open_in_memory().unwrap();
    server::auth::set_password(&db, PW).unwrap();
    app(db)
}

async fn login(app: &Router) -> String {
    let (s, c, _) = req(app, "POST", "/api/login", Some(json!({"password": PW})), None, "1.1.1.1").await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let c = c.expect("session cookie");
    assert!(c.contains("HttpOnly") && c.contains("Secure") && c.contains("SameSite=Strict"));
    c.split(';').next().unwrap().to_string()
}

struct Client {
    app: Router,
    cookie: String,
}

async fn test_app() -> Client {
    let app = fresh_app();
    let cookie = login(&app).await;
    Client { app, cookie }
}

async fn call(c: &Client, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let (s, _, v) = req(&c.app, method, uri, body, Some(&c.cookie), "1.1.1.1").await;
    (s, v)
}

#[tokio::test]
async fn data_requires_login() {
    let app = fresh_app();
    for (m, u) in [("GET", "/api/columns"), ("GET", "/api/notes"), ("POST", "/api/notes")] {
        let (s, _, _) = req(&app, m, u, Some(json!({"body": "x"})), None, "1.1.1.1").await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{m} {u}");
    }
    let (s, _, _) = req(&app, "GET", "/api/columns", None, Some("diary_session=forged"), "1.1.1.1").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _, _) = req(&app, "GET", "/api/session", None, None, "1.1.1.1").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn login_logout_cycle() {
    let app = fresh_app();
    let (s, c, _) = req(&app, "POST", "/api/login", Some(json!({"password": "nope"})), None, "2.2.2.2").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert!(c.is_none());

    let cookie = login(&app).await;
    let (s, _, _) = req(&app, "GET", "/api/session", None, Some(&cookie), "1.1.1.1").await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, _) = req(&app, "GET", "/api/columns", None, Some(&cookie), "1.1.1.1").await;
    assert_eq!(s, StatusCode::OK);

    let (s, _, _) = req(&app, "POST", "/api/logout", None, Some(&cookie), "1.1.1.1").await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, _) = req(&app, "GET", "/api/columns", None, Some(&cookie), "1.1.1.1").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "token dead after logout");
}

#[tokio::test]
async fn failed_logins_are_rate_limited_per_ip() {
    let app = fresh_app();
    for _ in 0..5 {
        let (s, _, _) = req(&app, "POST", "/api/login", Some(json!({"password": "bad"})), None, "6.6.6.6").await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
    }
    // even the right password is refused while locked out
    let (s, _, _) = req(&app, "POST", "/api/login", Some(json!({"password": PW})), None, "6.6.6.6").await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    // a different client is unaffected
    login(&app).await;
}

#[tokio::test]
async fn changing_password_signs_everyone_out() {
    let path = std::env::temp_dir().join(format!("diary-test-{}.db", std::process::id()));
    let path = path.to_str().unwrap().to_string();
    let _ = std::fs::remove_file(&path);
    server::auth::set_password(&Db::open(&path).unwrap(), PW).unwrap();
    let app = app(Db::open(&path).unwrap());
    let cookie = login(&app).await;
    let (s, _, _) = req(&app, "GET", "/api/session", None, Some(&cookie), "1.1.1.1").await;
    assert_eq!(s, StatusCode::NO_CONTENT);

    // what `diary set-password` does, via a second connection
    server::auth::set_password(&Db::open(&path).unwrap(), "a brand new password").unwrap();
    let (s, _, _) = req(&app, "GET", "/api/session", None, Some(&cookie), "1.1.1.1").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _, _) = req(&app, "POST", "/api/login", Some(json!({"password": PW})), None, "3.3.3.3").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "old password no longer works");
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{path}{ext}"));
    }
}

#[tokio::test]
async fn login_without_password_configured() {
    let app = app(Db::open_in_memory().unwrap());
    let (s, _, _) = req(&app, "POST", "/api/login", Some(json!({"password": "x"})), None, "1.1.1.1").await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn column_crud() {
    let app = test_app().await;
    let (s, c) = call(&app, "POST", "/api/columns", Some(json!({"title": "  Running  "}))).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(c["title"], "Running");
    assert_eq!(c["position"], 0);
    let id = c["id"].as_i64().unwrap();

    let (_, c2) = call(&app, "POST", "/api/columns", Some(json!({"title": "Job"}))).await;
    assert_eq!(c2["position"], 1);

    let (s, c) = call(&app, "PATCH", &format!("/api/columns/{id}"), Some(json!({"title": "Marathon", "archived": true}))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(c["title"], "Marathon");
    assert_eq!(c["archived"], true);

    let (_, list) = call(&app, "GET", "/api/columns", None).await;
    assert_eq!(list.as_array().unwrap().len(), 2);

    let (s, _) = call(&app, "DELETE", &format!("/api/columns/{id}"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = call(&app, "DELETE", &format!("/api/columns/{id}"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn rejects_empty_input() {
    let app = test_app().await;
    let (s, _) = call(&app, "POST", "/api/columns", Some(json!({"title": "   "}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = call(&app, "POST", "/api/notes", Some(json!({"body": ""}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn posts_have_server_timestamps_and_cascade() {
    let app = test_app().await;
    let (_, c) = call(&app, "POST", "/api/columns", Some(json!({"title": "Health"}))).await;
    let cid = c["id"].as_i64().unwrap();

    let (s, p) = call(&app, "POST", &format!("/api/columns/{cid}/posts"), Some(json!({"body": "first", "created_at": "1999-01-01T00:00:00Z"}))).await;
    assert_eq!(s, StatusCode::CREATED);
    let created = p["created_at"].as_str().unwrap();
    assert!(created.starts_with("20"), "server sets timestamp, got {created}");
    assert_eq!(p["created_at"], p["updated_at"]);
    let pid = p["id"].as_i64().unwrap();

    call(&app, "POST", &format!("/api/columns/{cid}/posts"), Some(json!({"body": "second"}))).await;
    let (_, posts) = call(&app, "GET", &format!("/api/columns/{cid}/posts"), None).await;
    let posts = posts.as_array().unwrap();
    assert_eq!(posts.len(), 2);
    assert_eq!(posts[0]["body"], "second", "newest first");

    let (_, cols) = call(&app, "GET", "/api/columns", None).await;
    assert_eq!(cols[0]["post_count"], 2);

    let (s, p) = call(&app, "PATCH", &format!("/api/posts/{pid}"), Some(json!({"body": "edited"}))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(p["body"], "edited");

    call(&app, "DELETE", &format!("/api/columns/{cid}"), None).await;
    let (s, _) = call(&app, "PATCH", &format!("/api/posts/{pid}"), Some(json!({"body": "x"}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "posts deleted with their column");
}

#[tokio::test]
async fn posts_404_for_missing_column() {
    let app = test_app().await;
    let (s, _) = call(&app, "GET", "/api/columns/42/posts", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(&app, "POST", "/api/columns/42/posts", Some(json!({"body": "hi"}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn notes_crud() {
    let app = test_app().await;
    let (s, n) = call(&app, "POST", "/api/notes", Some(json!({"body": "insight"}))).await;
    assert_eq!(s, StatusCode::CREATED);
    let id = n["id"].as_i64().unwrap();
    let (_, n) = call(&app, "PATCH", &format!("/api/notes/{id}"), Some(json!({"body": "better insight"}))).await;
    assert_eq!(n["body"], "better insight");
    let (_, list) = call(&app, "GET", "/api/notes", None).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    let (s, _) = call(&app, "DELETE", &format!("/api/notes/{id}"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn todos_require_login() {
    let app = fresh_app();
    for (m, u) in [("GET", "/api/todos"), ("POST", "/api/todos"), ("PATCH", "/api/todos/1"), ("DELETE", "/api/todos/1")] {
        let (s, _, _) = req(&app, m, u, Some(json!({"title": "x"})), None, "1.1.1.1").await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{m} {u}");
    }
}

#[tokio::test]
async fn todo_create_and_validate() {
    let app = test_app().await;
    let (s, t) = call(&app, "POST", "/api/todos", Some(json!({"title": "  Book dentist ", "urgent": true, "important": true, "deadline": "2026-12-10"}))).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(t["title"], "Book dentist");
    assert_eq!(t["urgent"], true);
    assert_eq!(t["important"], true);
    assert_eq!(t["deadline"], "2026-12-10");
    assert_eq!(t["status"], "open");
    assert_eq!(t["closed_at"], Value::Null);

    // urgent/important/deadline are all optional; a blank deadline means none
    let (s, t) = call(&app, "POST", "/api/todos", Some(json!({"title": "Read a book", "deadline": ""}))).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(t["urgent"], false);
    assert_eq!(t["important"], false);
    assert_eq!(t["deadline"], Value::Null);

    for bad in [json!({"title": "  "}), json!({"title": "x", "deadline": "next week"}), json!({"title": "x", "deadline": "2026-02-30"})] {
        let (s, _) = call(&app, "POST", "/api/todos", Some(bad.clone())).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}");
    }
}

#[tokio::test]
async fn todo_lifecycle() {
    let app = test_app().await;
    let (_, t) = call(&app, "POST", "/api/todos", Some(json!({"title": "Gym", "deadline": "2026-12-01"}))).await;
    let id = t["id"].as_i64().unwrap();
    let url = format!("/api/todos/{id}");

    // move quadrant and clear the deadline
    let (s, t) = call(&app, "PATCH", &url, Some(json!({"important": true, "deadline": ""}))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(t["important"], true);
    assert_eq!(t["deadline"], Value::Null);
    let (s, _) = call(&app, "PATCH", &url, Some(json!({"deadline": "soon"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // done stamps closed_at
    let (_, t) = call(&app, "PATCH", &url, Some(json!({"status": "done"}))).await;
    assert_eq!(t["status"], "done");
    assert!(t["closed_at"].is_string());

    // didn't do, with a reason
    let (_, t) = call(&app, "PATCH", &url, Some(json!({"status": "skipped", "reason": "  Too tired "}))).await;
    assert_eq!(t["status"], "skipped");
    assert_eq!(t["reason"], "Too tired");
    let closed = t["closed_at"].clone();
    // editing the reason keeps closed_at; a blank reason clears it
    let (_, t) = call(&app, "PATCH", &url, Some(json!({"reason": "   "}))).await;
    assert_eq!(t["reason"], Value::Null);
    assert_eq!(t["closed_at"], closed);

    // reopening clears closed_at and reason
    call(&app, "PATCH", &url, Some(json!({"reason": "busy"}))).await;
    let (_, t) = call(&app, "PATCH", &url, Some(json!({"status": "open"}))).await;
    assert_eq!(t["status"], "open");
    assert_eq!(t["closed_at"], Value::Null);
    assert_eq!(t["reason"], Value::Null);

    let (s, _) = call(&app, "PATCH", "/api/todos/999", Some(json!({"status": "done"}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(&app, "DELETE", &url, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = call(&app, "DELETE", &url, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

fn titles(list: &Value, field: &str) -> Vec<String> {
    list.as_array().unwrap().iter().map(|t| t[field].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn todos_list_order() {
    let app = test_app().await;
    let mk = |title: &str| json!({"title": title});
    let (_, a) = call(&app, "POST", "/api/todos", Some(mk("a"))).await;
    let (_, b) = call(&app, "POST", "/api/todos", Some(mk("b"))).await;
    let (_, c) = call(&app, "POST", "/api/todos", Some(mk("c"))).await;
    let (_, list) = call(&app, "GET", "/api/todos", None).await;
    assert_eq!(titles(&list, "title"), ["a", "b", "c"], "new items go to the end");

    let ids = json!({"ids": [c["id"], a["id"], b["id"]]});
    let (s, _) = call(&app, "PUT", "/api/todos/order", Some(ids)).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, list) = call(&app, "GET", "/api/todos", None).await;
    assert_eq!(titles(&list, "title"), ["c", "a", "b"]);

    // closing puts an item first; reopening or changing quadrant puts it last
    call(&app, "PATCH", &format!("/api/todos/{}", b["id"]), Some(json!({"status": "done"}))).await;
    let (_, list) = call(&app, "GET", "/api/todos", None).await;
    assert_eq!(titles(&list, "title"), ["b", "c", "a"]);
    call(&app, "PATCH", &format!("/api/todos/{}", c["id"]), Some(json!({"urgent": true}))).await;
    let (_, list) = call(&app, "GET", "/api/todos", None).await;
    assert_eq!(titles(&list, "title"), ["b", "a", "c"]);
}

#[tokio::test]
async fn notes_reorder() {
    let app = test_app().await;
    let (_, a) = call(&app, "POST", "/api/notes", Some(json!({"body": "a"}))).await;
    let (_, b) = call(&app, "POST", "/api/notes", Some(json!({"body": "b"}))).await;
    let (_, list) = call(&app, "GET", "/api/notes", None).await;
    assert_eq!(titles(&list, "body"), ["b", "a"], "new notes on top");
    call(&app, "PUT", "/api/notes/order", Some(json!({"ids": [a["id"], b["id"]]}))).await;
    call(&app, "POST", "/api/notes", Some(json!({"body": "c"}))).await;
    let (_, list) = call(&app, "GET", "/api/notes", None).await;
    assert_eq!(titles(&list, "body"), ["c", "a", "b"]);
}

#[tokio::test]
async fn posts_reorder_and_move_between_columns() {
    let app = test_app().await;
    let (_, c1) = call(&app, "POST", "/api/columns", Some(json!({"title": "One"}))).await;
    let (_, c2) = call(&app, "POST", "/api/columns", Some(json!({"title": "Two"}))).await;
    let (c1, c2) = (c1["id"].as_i64().unwrap(), c2["id"].as_i64().unwrap());
    let (_, p1) = call(&app, "POST", &format!("/api/columns/{c1}/posts"), Some(json!({"body": "p1"}))).await;
    let (_, p2) = call(&app, "POST", &format!("/api/columns/{c1}/posts"), Some(json!({"body": "p2"}))).await;
    let (_, q1) = call(&app, "POST", &format!("/api/columns/{c2}/posts"), Some(json!({"body": "q1"}))).await;

    // move p2 into column two, below q1
    let (s, _) = call(&app, "PUT", &format!("/api/columns/{c2}/posts/order"), Some(json!({"ids": [q1["id"], p2["id"]]}))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, l1) = call(&app, "GET", &format!("/api/columns/{c1}/posts"), None).await;
    let (_, l2) = call(&app, "GET", &format!("/api/columns/{c2}/posts"), None).await;
    assert_eq!(titles(&l1, "body"), ["p1"]);
    assert_eq!(titles(&l2, "body"), ["q1", "p2"]);
    assert_eq!(l2[1]["column_id"], c2);
    let _ = p1;

    let (s, _) = call(&app, "PUT", "/api/columns/999/posts/order", Some(json!({"ids": []}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    call(&app, "PUT", "/api/columns/order", Some(json!({"ids": [c2, c1]}))).await;
    let (_, cols) = call(&app, "GET", "/api/columns", None).await;
    assert_eq!(titles(&cols, "title"), ["Two", "One"]);
}
