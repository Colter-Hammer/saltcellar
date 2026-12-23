//! Settings › Rules & payees through the API.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use serde_json::{Value, json};

use super::{App, get, send, set_up, with};

async fn set_mode(app: &App, id: i64, mode: &str) -> (StatusCode, Value) {
    let request = Request::put(format!("/api/v1/payees/{id}/review-mode"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "review_mode": mode }).to_string()))
        .unwrap();
    send(app.router.clone(), with(&app.cookie, request)).await
}

async fn payees(app: &App) -> Value {
    let (status, body) = send(app.router.clone(), with(&app.cookie, get("/api/v1/payees"))).await;
    assert_eq!(status, StatusCode::OK);
    body["payees"].clone()
}

#[tokio::test]
async fn a_review_setting_is_listed_changed_and_kept() {
    let app = set_up().await;
    sqlx::query("INSERT INTO payees (id, name) VALUES (7, 'Corner Market')")
        .execute(&app.pool)
        .await
        .unwrap();
    let listed = |mode: &str| json!([{ "id": 7, "name": "Corner Market", "review_mode": mode }]);
    assert_eq!(payees(&app).await, listed("auto"));

    for mode in ["always", "never", "auto"] {
        assert_eq!(set_mode(&app, 7, mode).await.0, StatusCode::NO_CONTENT);
        assert_eq!(payees(&app).await, listed(mode));
    }
}

#[tokio::test]
async fn an_unknown_payee_or_setting_is_refused() {
    let app = set_up().await;
    let (status, body) = set_mode(&app, 99, "always").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "not_found");
    let (status, body) = set_mode(&app, 99, "sometimes").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_body");
}
