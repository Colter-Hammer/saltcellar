//! Editing a transaction's payee, memo, tags and exclusion, and the two filters that came with it.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use serde_json::{Value, json};

use super::{App, get, send, set_up, with};

async fn call(app: &App, method: &str, uri: &str, body: &Value) -> (StatusCode, Value) {
    let request = if method == "GET" {
        get(uri)
    } else {
        Request::builder()
            .method(method)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    send(app.router.clone(), with(&app.cookie, request)).await
}

/// Two imported rows of one payee: 1 quiet and uncategorized, 2 categorized by history.
async fn ledger() -> App {
    let app = set_up().await;
    sqlx::query(
        r"INSERT INTO accounts (id, name, type, role) VALUES (1, 'Checking', 'checking', 'budgeted');
          INSERT INTO category_groups (id, name) VALUES (1, 'Food');
          INSERT INTO categories (id, group_id, name) VALUES (1, 1, 'Groceries');
          INSERT INTO payees (id, name) VALUES (1, 'Corner Market');
          INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, payee_id,
              category_id, categorized_by, review_quiet, source, dedupe_key)
            VALUES (1, 1, '2026-01-02', -1250, 'MKT', 1, NULL, NULL, 1, 'import', 'a'),
                   (2, 1, '2026-01-03', -100, 'MKT', 1, 1, 'history', 0, 'import', 'b');",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    app
}

async fn ids(app: &App, query: &str) -> Vec<i64> {
    let uri = format!("/api/v1/transactions?{query}");
    let (status, page) = call(app, "GET", &uri, &Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    page["transactions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_i64().unwrap())
        .collect()
}

#[tokio::test]
async fn a_change_writes_what_is_given_to_this_row_only() {
    let app = ledger().await;
    let body = json!({ "payee": " Fake Bakery ", "memo": "lunch", "tags": ["#trip"] });
    let (status, row) = call(&app, "PATCH", "/api/v1/transactions/1", &body).await;
    assert_eq!(status, StatusCode::OK, "{row}");
    assert_eq!(row["payee"], "Fake Bakery");
    assert_eq!(row["memo"], "lunch");
    assert_eq!(row["tags"], json!(["trip"]));
    assert_eq!(row["excluded"], false);
    let (_, row) = call(
        &app,
        "PATCH",
        "/api/v1/transactions/1",
        &json!({ "excluded": true }),
    )
    .await;
    assert_eq!(row["excluded"], true);
    assert_eq!(row["memo"], "lunch");
    let (_, other) = call(&app, "GET", "/api/v1/transactions/2", &Value::Null).await;
    assert_eq!(other["payee"], "Corner Market");
}

#[tokio::test]
async fn a_bad_field_or_an_unknown_row_is_refused() {
    let app = ledger().await;
    let body = json!({ "memo": "kept out", "tags": ["no!"] });
    let (status, refused) = call(&app, "PATCH", "/api/v1/transactions/1", &body).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused["error"]["fields"]["tags"].is_string(), "{refused}");
    let (_, row) = call(&app, "GET", "/api/v1/transactions/1", &Value::Null).await;
    assert_eq!(row["memo"], Value::Null);
    let (status, _) = call(&app, "PATCH", "/api/v1/transactions/99", &json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_new_filters_list_their_rows() {
    let app = ledger().await;
    assert_eq!(ids(&app, "auto_categorized=true").await, [2]);
    assert_eq!(ids(&app, "imported_uncategorized=true").await, [1]);
    let (status, _) = call(
        &app,
        "GET",
        "/api/v1/transactions?auto_categorized=yes",
        &Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
