//! Settings › Rules & payees through the API.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use serde_json::{Value, json};

use super::{App, get, post, send, set_up, with};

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
    let listed = |mode: &str| json!([{ "id": 7, "name": "Corner Market", "review_mode": mode, "look_alikes": [] }]);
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

async fn call(app: &App, request: Request<Body>) -> (StatusCode, Value) {
    send(app.router.clone(), with(&app.cookie, request)).await
}

async fn aliases(app: &App, id: i64) -> Value {
    let (status, body) = call(app, get(&format!("/api/v1/payees/{id}/aliases"))).await;
    assert_eq!(status, StatusCode::OK);
    body["aliases"].clone()
}

#[tokio::test]
async fn aliases_are_added_listed_removed_and_move_with_a_merge() {
    let app = set_up().await;
    sqlx::query("INSERT INTO payees (id, name) VALUES (1, 'Demo Cafe'), (2, 'Demo Stall')")
        .execute(&app.pool)
        .await
        .unwrap();
    for (id, spelling) in [(1, "SQ *DEMO CAFE #2"), (2, "market stall 9")] {
        let body = json!({ "spelling": spelling });
        let request = post(&format!("/api/v1/payees/{id}/aliases"), &body);
        assert_eq!(call(&app, request).await.0, StatusCode::NO_CONTENT);
    }
    assert_eq!(aliases(&app, 1).await, json!(["demo cafe"]));
    let taken = post(
        "/api/v1/payees/2/aliases",
        &json!({ "spelling": "Demo Cafe" }),
    );
    let (status, body) = call(&app, taken).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["error"]["fields"]["spelling"],
        "That spelling already belongs to Demo Cafe."
    );

    let (status, body) = call(&app, post("/api/v1/payees/2/merge", &json!({ "into": 1 }))).await;
    assert_eq!(
        (status, body),
        (StatusCode::OK, json!({ "transactions": 0 }))
    );
    assert_eq!(
        aliases(&app, 1).await,
        json!(["demo cafe", "demo stall", "market stall"])
    );

    let remove = |spelling: &str| {
        Request::delete(format!("/api/v1/payees/1/aliases?spelling={spelling}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::empty())
            .unwrap()
    };
    assert_eq!(
        call(&app, remove("market%20stall")).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, remove("market%20stall")).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(aliases(&app, 1).await, json!(["demo cafe", "demo stall"]));
}

#[tokio::test]
async fn a_merge_needs_two_payees_that_exist() {
    let app = set_up().await;
    sqlx::query("INSERT INTO payees (id, name) VALUES (1, 'Demo Cafe')")
        .execute(&app.pool)
        .await
        .unwrap();
    let merge = |from: i64, into: i64| {
        post(
            &format!("/api/v1/payees/{from}/merge"),
            &json!({ "into": into }),
        )
    };
    assert_eq!(call(&app, merge(9, 1)).await.0, StatusCode::NOT_FOUND);
    for into in [1, 9] {
        let (status, body) = call(&app, merge(1, into)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["error"]["code"], "validation_failed");
    }
}
