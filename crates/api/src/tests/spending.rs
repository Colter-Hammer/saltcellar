//! The Spending report through the API: the rows are every expense and uncategorized line of the
//! range, each once.

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::budgets::call;
use super::{App, set_up};

/// Spending groups `Everyday` with `Gas` (1) and `Food` (2), `Fun` with `Games` (3), and `Quiet`
/// with `Idle` (4); `Pay` (income) with `Salary` (5). Accounts 1 and 3 are budgeted, 2 is tracking.
pub(super) async fn stocked() -> App {
    let app = set_up().await;
    sqlx::raw_sql(
        "INSERT INTO category_groups (id, name, kind, sort_order) VALUES
           (1, 'Everyday', 'expense', 0), (2, 'Fun', 'expense', 1), (3, 'Quiet', 'expense', 2),
           (4, 'Pay', 'income', 3);
         INSERT INTO categories (id, group_id, name, sort_order) VALUES
           (1, 1, 'Gas', 0), (2, 1, 'Food', 1), (3, 2, 'Games', 0), (4, 3, 'Idle', 0),
           (5, 4, 'Salary', 0);
         INSERT INTO accounts (id, name, type, role) VALUES
           (1, 'Checking', 'checking', 'budgeted'), (2, 'Rainy day', 'savings', 'tracking'),
           (3, 'Card', 'credit_card', 'budgeted');",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    app
}

pub(super) async fn row(
    app: &App,
    account: i64,
    date: &str,
    category: Option<i64>,
    amount: i64,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO transactions (account_id, date, amount_minor, category_id, raw_description,
                                   source, dedupe_key)
         VALUES (?, ?, ?, ?, 'ROW', 'import', hex(randomblob(8))) RETURNING id",
    )
    .bind(account)
    .bind(date)
    .bind(amount)
    .bind(category)
    .fetch_one(&app.pool)
    .await
    .unwrap()
}

pub(super) async fn report(app: &App, from: &str, to: &str) -> Value {
    let uri = format!("/api/v1/reports/spending?from={from}&to={to}");
    let (status, body) = call(app, "GET", &uri, &Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let lines: i64 = sqlx::query_scalar(
        "SELECT coalesce(-sum(l.amount_minor), 0) FROM v_category_lines l
         LEFT JOIN categories c ON c.id = l.category_id
         LEFT JOIN category_groups g ON g.id = c.group_id
         WHERE l.date BETWEEN ? AND ? AND (g.kind = 'expense' OR l.category_id IS NULL)",
    )
    .bind(from)
    .bind(to)
    .fetch_one(&app.pool)
    .await
    .unwrap();
    let rows: i64 = body["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["spent_minor"].as_i64().unwrap())
        .sum::<i64>()
        + body["uncategorized_minor"].as_i64().unwrap_or(0);
    assert_eq!(body["total_minor"].as_i64(), Some(rows), "{body}");
    assert_eq!(rows, lines, "{body}");
    body
}

#[tokio::test]
async fn the_rows_are_the_range_s_spending_by_group_and_category() {
    let app = stocked().await;
    row(&app, 1, "2026-10-01", Some(1), -500).await;
    row(&app, 1, "2026-10-31", Some(2), -300).await;
    // Refunds outweigh spending in Fun.
    row(&app, 1, "2026-10-05", Some(3), -100).await;
    row(&app, 1, "2026-10-06", Some(3), 250).await;
    row(&app, 1, "2026-10-07", None, -40).await;
    // Income, a tracking account, and the days either side: none of them count.
    row(&app, 1, "2026-10-07", Some(5), 9000).await;
    row(&app, 2, "2026-10-07", Some(1), -70).await;
    row(&app, 1, "2026-09-30", Some(1), -11).await;
    row(&app, 1, "2026-11-01", Some(4), -13).await;

    assert_eq!(
        report(&app, "2026-10-01", "2026-10-31").await,
        json!({
            "groups": [
                { "group_id": 1, "name": "Everyday", "spent_minor": 800, "categories": [
                    { "category_id": 1, "name": "Gas", "spent_minor": 500 },
                    { "category_id": 2, "name": "Food", "spent_minor": 300 },
                ]},
                { "group_id": 2, "name": "Fun", "spent_minor": -150, "categories": [
                    { "category_id": 3, "name": "Games", "spent_minor": -150 },
                ]},
            ],
            "uncategorized_minor": 40,
            "total_minor": 690,
        })
    );
    // A range with nothing in it.
    assert_eq!(
        report(&app, "2025-01-01", "2025-12-31").await,
        json!({ "groups": [], "uncategorized_minor": null, "total_minor": 0 })
    );
}

#[tokio::test]
async fn split_lines_count_in_their_own_categories_and_excluded_rows_nowhere() {
    let app = stocked().await;
    let split = row(&app, 1, "2026-10-03", None, -100).await;
    sqlx::query(
        "INSERT INTO transaction_splits (transaction_id, category_id, amount_minor)
         VALUES (?1, 1, -60), (?1, 3, -40)",
    )
    .bind(split)
    .execute(&app.pool)
    .await
    .unwrap();
    let excluded = row(&app, 1, "2026-10-04", Some(2), -5000).await;
    sqlx::query("UPDATE transactions SET exclude_from_budget = 1 WHERE id = ?")
        .bind(excluded)
        .execute(&app.pool)
        .await
        .unwrap();

    // Neither leg of a transfer between budgeted accounts counts.
    let out = row(&app, 1, "2026-10-05", None, -900).await;
    let into = row(&app, 3, "2026-10-05", None, 900).await;
    sqlx::query(
        "INSERT INTO transfers (from_txn_id, to_txn_id, from_account_id, to_account_id, matched_by)
         VALUES (?, ?, 1, 3, 'manual')",
    )
    .bind(out)
    .bind(into)
    .execute(&app.pool)
    .await
    .unwrap();

    let body = report(&app, "2026-10-01", "2026-10-31").await;
    assert_eq!(body["total_minor"], 100);
    assert_eq!(body["groups"][0]["spent_minor"], 60);
    assert_eq!(body["groups"][1]["spent_minor"], 40);
    assert_eq!(body["uncategorized_minor"], Value::Null);
}

#[tokio::test]
async fn a_range_that_is_not_two_dates_in_order_is_refused() {
    let app = stocked().await;
    for query in [
        "",
        "?from=2026-10-01",
        "?from=2026-10-01&to=soon",
        "?from=2026-02-30&to=2026-03-01",
        "?from=2026-10-02&to=2026-10-01",
    ] {
        let uri = format!("/api/v1/reports/spending{query}");
        let (status, body) = call(&app, "GET", &uri, &Value::Null).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(body["error"]["code"], "invalid_filter", "{query}");
    }
}
