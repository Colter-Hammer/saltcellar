//! The Review inbox: what it says about each row, its pages and its count.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use serde_json::{Value, json};

use super::{App, get, send, set_up, with};

async fn read(app: &App, uri: &str) -> (StatusCode, Value) {
    send(app.router.clone(), with(&app.cookie, get(uri))).await
}

#[tokio::test]
async fn the_inbox_lists_what_waits_and_the_count_matches() {
    let app = set_up().await;
    sqlx::query(
        r"INSERT INTO accounts (id, name, type, role) VALUES (1, 'Checking', 'checking', 'budgeted');
          INSERT INTO category_groups (id, name) VALUES (1, 'Food');
          INSERT INTO categories (id, group_id, name) VALUES (1, 1, 'Groceries'), (2, 1, 'Snacks');
          INSERT INTO payees (id, name) VALUES (1, 'Corner Market');
          INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, payee_id,
              category_id, categorization_reason, source, dedupe_key)
            VALUES (1, 1, '2026-01-01', -100, 'MKT', 1, 1, NULL, 'import', 'a'),
                   (2, 1, '2026-01-02', -100, 'MKT', 1, 1, NULL, 'import', 'b'),
                   (3, 1, '2026-01-03', -100, 'MKT', 1, 2, NULL, 'import', 'c'),
                   (4, 1, '2026-01-04', -1250, 'MKT 7', 1, NULL, 'mixed history', 'import', 'd'),
                   (5, 1, '2026-01-05', -300, 'FEE', NULL, NULL, NULL, 'import', 'e');",
    )
    .execute(&app.pool)
    .await
    .unwrap();

    let (status, page) = read(&app, "/api/v1/review").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let first = &page["items"][0];
    assert_eq!(first["transaction"]["id"], 4);
    assert_eq!(first["transaction"]["raw_description"], "MKT 7");
    assert_eq!(first["reason"], "mixed history");
    assert_eq!(first["review_mode"], "auto");
    assert_eq!(
        first["suggestions"],
        json!([
            { "category_id": 1, "category": "Groceries", "confidence": 66 },
            { "category_id": 2, "category": "Snacks", "confidence": 33 },
        ])
    );
    let second = &page["items"][1];
    assert_eq!(
        (&second["payee_id"], &second["review_mode"]),
        (&Value::Null, &Value::Null)
    );
    assert_eq!(page["next_cursor"], Value::Null);
    let (_, count) = read(&app, "/api/v1/review/count").await;
    assert_eq!(count, json!({ "count": 2 }));

    let (_, page) = read(&app, "/api/v1/review?limit=1").await;
    let after = page["next_cursor"].as_str().unwrap();
    let (_, page) = read(&app, &format!("/api/v1/review?after={after}")).await;
    assert_eq!(page["items"][0]["transaction"]["id"], 5);
    for bad in ["after=nope", "limit=0", "limit=101", "limit=x"] {
        let (status, _) = read(&app, &format!("/api/v1/review?{bad}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }
}

#[tokio::test]
async fn undo_puts_a_picked_row_back_in_the_inbox_once() {
    async fn call(app: &App, method: &str, uri: &str, body: &Value) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        send(app.router.clone(), with(&app.cookie, request)).await
    }
    let app = set_up().await;
    sqlx::query(
        r"INSERT INTO accounts (id, name, type, role) VALUES (1, 'Checking', 'checking', 'budgeted');
          INSERT INTO category_groups (id, name) VALUES (1, 'Food');
          INSERT INTO categories (id, group_id, name) VALUES (1, 1, 'Groceries');
          INSERT INTO transactions (id, account_id, date, amount_minor, raw_description,
              categorization_reason, source, dedupe_key)
            VALUES (1, 1, '2026-01-01', -100, 'MKT', 'new payee', 'import', 'a');",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    let (_, before) = read(&app, "/api/v1/review").await;

    let pick = json!({ "category_id": 1 });
    let (status, _) = call(&app, "PUT", "/api/v1/transactions/1/category", &pick).await;
    assert_eq!(status, StatusCode::OK);
    let (_, count) = read(&app, "/api/v1/review/count").await;
    assert_eq!(count, json!({ "count": 0 }));

    let (status, _) = call(&app, "POST", "/api/v1/review/1/undo", &json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(read(&app, "/api/v1/review").await.1, before);

    let (status, body) = call(&app, "POST", "/api/v1/review/1/undo", &json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "cant_undo");
    let (status, _) = call(&app, "POST", "/api/v1/review/9/undo", &json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
