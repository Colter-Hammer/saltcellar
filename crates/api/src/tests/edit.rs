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

/// `ledger`, with two more categories, and row 3 a transfer leg.
async fn split_ledger() -> App {
    let app = ledger().await;
    sqlx::query(
        r"INSERT INTO categories (id, group_id, name) VALUES (2, 1, 'Dining out'), (3, 1, 'Snacks');
          INSERT INTO accounts (id, name, type, role) VALUES (2, 'Savings', 'savings', 'budgeted');
          INSERT INTO transactions (id, account_id, date, amount_minor, raw_description,
              categorized_by, source, dedupe_key)
            VALUES (3, 1, '2026-01-04', -500, 'MOVE', 'transfer', 'import', 'c');
          INSERT INTO transfers (from_account_id, to_account_id, from_txn_id, matched_by)
            VALUES (1, 2, 3, 'import');",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    app
}

fn lines(amounts: &[(i64, i64)]) -> Value {
    let lines: Vec<Value> = amounts
        .iter()
        .map(|(category, amount)| json!({ "category_id": category, "amount_minor": amount }))
        .collect();
    json!({ "lines": lines })
}

#[tokio::test]
async fn splitting_a_row_moves_it_to_its_lines_categories() {
    let app = split_ledger().await;
    let uri = "/api/v1/transactions/2/splits";
    let (status, row) = call(&app, "PUT", uri, &lines(&[(1, -50), (2, -30), (3, -20)])).await;
    assert_eq!(status, StatusCode::OK, "{row}");
    assert_eq!(row["split"], true);
    assert_eq!(row["split_categories"], 3);
    assert_eq!(row["category"], Value::Null);
    let reason = row["categorization_reason"].as_str().unwrap();
    assert!(reason.starts_with("Set by "), "{reason}");
    // It counts per line, once each, and in each line's category filter.
    let counted: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT category_id, amount_minor FROM v_category_lines WHERE txn_id = 2 ORDER BY 1",
    )
    .fetch_all(&app.pool)
    .await
    .unwrap();
    assert_eq!(counted, [(1, -50), (2, -30), (3, -20)]);
    assert_eq!(ids(&app, "category=2").await, [2]);
    assert_eq!(ids(&app, "auto_categorized=true").await, Vec::<i64>::new());
    let feedback: Vec<(Option<i64>, Option<String>, Option<i64>)> = sqlx::query_as(
        "SELECT previous_category_id, previous_by, final_category_id FROM categorization_feedback",
    )
    .fetch_all(&app.pool)
    .await
    .unwrap();
    assert_eq!(feedback, [(Some(1), Some("history".to_owned()), None)]);
}

#[tokio::test]
async fn a_split_that_doesnt_fit_changes_nothing() {
    let app = split_ledger().await;
    for (id, body, expected) in [
        (
            2,
            lines(&[(1, -50), (2, -40)]),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            2,
            lines(&[(1, -50), (99, -50)]),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (2, lines(&[]), StatusCode::UNPROCESSABLE_ENTITY),
        (3, lines(&[(1, -200), (2, -300)]), StatusCode::CONFLICT),
        (99, lines(&[(1, -50)]), StatusCode::NOT_FOUND),
    ] {
        let uri = format!("/api/v1/transactions/{id}/splits");
        let (status, refused) = call(&app, "PUT", &uri, &body).await;
        assert_eq!(status, expected, "{refused}");
    }
    let (_, row) = call(&app, "GET", "/api/v1/transactions/2", &Value::Null).await;
    assert_eq!(
        (&row["split"], &row["category_id"]),
        (&json!(false), &json!(1))
    );
    let (_, leg) = call(&app, "GET", "/api/v1/transactions/3", &Value::Null).await;
    assert_eq!(leg["split"], false);
}

#[tokio::test]
async fn one_line_in_the_category_it_has_changes_nothing() {
    let app = split_ledger().await;
    let uri = "/api/v1/transactions/2/splits";
    let (status, _) = call(&app, "PUT", uri, &lines(&[(1, -100)])).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ids(&app, "auto_categorized=true").await, [2]);
}
