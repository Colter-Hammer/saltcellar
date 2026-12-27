//! The accuracy page's numbers over seeded feedback. The clock is at 2026-10-28T09:00Z.

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::{App, get, send, set_up, with};

async fn read(app: &App) -> Value {
    let (status, body) = send(
        app.router.clone(),
        with(&app.cookie, get("/api/v1/categorizer-accuracy")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn exec(app: &App, sql: &'static str) {
    sqlx::raw_sql(sql).execute(&app.pool).await.unwrap();
}

#[tokio::test]
async fn the_numbers_match_the_feedback() {
    let app = set_up().await;
    let nothing = json!({ "applied": 0, "changed": 0 });
    let empty = read(&app).await;
    assert_eq!(
        (&empty["recent"], &empty["warning"], &empty["months"]),
        (&nothing, &json!(false), &json!([]))
    );

    // Applied by: rows 1-2 a rule, 3-6 history, 7 history in May. A person decided 8 and 9.
    exec(
        &app,
        r"INSERT INTO accounts (id, name, type, role) VALUES (1, 'Checking', 'checking', 'budgeted');
          INSERT INTO category_groups (id, name) VALUES (1, 'Food');
          INSERT INTO categories (id, group_id, name) VALUES (1, 1, 'Groceries'), (2, 1, 'Snacks');
          INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, category_id,
              categorized_by, source, dedupe_key, created_at)
            VALUES (1, 1, '2026-10-01', -100, 'A', 1, 'rule', 'import', '1', '2026-10-01T10:00:00.000Z'),
                   (2, 1, '2026-10-01', -100, 'A', 2, 'user', 'import', '2', '2026-10-01T10:00:00.000Z'),
                   (3, 1, '2026-10-01', -100, 'A', 1, 'history', 'import', '3', '2026-10-01T10:00:00.000Z'),
                   (4, 1, '2026-10-01', -100, 'A', 1, 'user', 'import', '4', '2026-10-01T10:00:00.000Z'),
                   (5, 1, '2026-10-01', -100, 'A', NULL, 'user', 'import', '5', '2026-09-01T10:00:00.000Z'),
                   (6, 1, '2026-10-01', -100, 'A', 1, 'history', 'import', '6', '2026-09-01T10:00:00.000Z'),
                   (7, 1, '2026-05-01', -100, 'A', 2, 'user', 'import', '7', '2026-05-01T10:00:00.000Z'),
                   (8, 1, '2026-10-01', -100, 'A', 1, 'user', 'import', '8', '2026-10-01T10:00:00.000Z'),
                   (9, 1, '2026-10-01', -100, 'A', 1, 'user', 'import', '9', '2026-10-01T10:00:00.000Z');
          INSERT INTO transaction_splits (transaction_id, category_id, amount_minor)
            VALUES (5, 1, -50), (5, 2, -50);
          -- 2 is changed twice and counts once; 4 is changed and put back; 5 is split.
          INSERT INTO categorization_feedback (transaction_id, previous_category_id, previous_by,
              final_category_id, top_suggestion_id, top_suggestion_by, created_at)
            VALUES (2, 1, 'rule', 2, NULL, NULL, '2026-10-02T10:00:00.000Z'),
                   (2, 2, 'user', 2, NULL, NULL, '2026-10-03T10:00:00.000Z'),
                   (4, 1, 'history', 2, NULL, NULL, '2026-10-02T10:00:00.000Z'),
                   (4, 2, 'user', 1, NULL, NULL, '2026-10-03T10:00:00.000Z'),
                   (5, 1, 'history', NULL, NULL, NULL, '2026-10-02T10:00:00.000Z'),
                   (7, 1, 'history', 2, NULL, NULL, '2026-05-02T10:00:00.000Z'),
                   (8, NULL, NULL, 1, 1, 'classifier', '2026-10-02T10:00:00.000Z'),
                   (9, NULL, NULL, 1, 2, 'classifier', '2026-10-02T10:00:00.000Z'),
                   (9, NULL, NULL, 1, 1, 'history', '2026-10-02T10:00:00.000Z'),
                   (9, NULL, NULL, 1, 1, 'history', '2026-05-02T10:00:00.000Z');",
    )
    .await;
    assert_eq!(
        read(&app).await,
        json!({
            "recent": { "applied": 6, "changed": 2 },
            "recent_rule": { "applied": 2, "changed": 1 },
            "recent_history": { "applied": 4, "changed": 1 },
            "warning": true,
            "history_suggestions": { "shown": 1, "picked": 1 },
            "classifier_suggestions": { "shown": 2, "picked": 1 },
            "months": [
                { "month": "2026-05", "applied": 1, "changed": 1 },
                { "month": "2026-09", "applied": 2, "changed": 1 },
                { "month": "2026-10", "applied": 4, "changed": 1 },
            ],
        })
    );
}

#[tokio::test]
async fn a_split_row_stays_changed_when_its_old_category_is_deleted() {
    let app = set_up().await;
    exec(
        &app,
        r"INSERT INTO accounts (id, name, type, role) VALUES (1, 'Checking', 'checking', 'budgeted');
          INSERT INTO category_groups (id, name) VALUES (1, 'Food');
          INSERT INTO categories (id, group_id, name) VALUES (1, 1, 'Groceries'), (2, 1, 'Snacks'), (3, 1, 'Old');
          INSERT INTO transactions (id, account_id, date, amount_minor, raw_description,
              categorized_by, source, dedupe_key, created_at)
            VALUES (1, 1, '2026-10-01', -100, 'A', 'user', 'import', '1', '2026-10-01T10:00:00.000Z');
          INSERT INTO transaction_splits (transaction_id, category_id, amount_minor)
            VALUES (1, 1, -50), (1, 2, -50);
          INSERT INTO categorization_feedback (transaction_id, previous_category_id, previous_by)
            VALUES (1, 3, 'rule');",
    )
    .await;
    db::delete_category(&app.pool, 3).await.unwrap();
    assert_eq!(
        read(&app).await["recent_rule"],
        json!({ "applied": 1, "changed": 1 })
    );
}

#[tokio::test]
async fn two_percent_changed_isnt_a_warning_yet() {
    let app = set_up().await;
    exec(
        &app,
        r"INSERT INTO accounts (id, name, type, role) VALUES (1, 'Checking', 'checking', 'budgeted');
          INSERT INTO category_groups (id, name) VALUES (1, 'Food');
          INSERT INTO categories (id, group_id, name) VALUES (1, 1, 'Groceries'), (2, 1, 'Snacks');
          WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 100)
          INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, category_id,
              categorized_by, source, dedupe_key, created_at)
            SELECT i, 1, '2026-10-01', -100, 'A', 1, 'history', 'import', i, '2026-10-01T10:00:00.000Z' FROM n;
          INSERT INTO categorization_feedback (transaction_id, previous_category_id, previous_by, final_category_id)
            VALUES (1, 1, 'history', 2), (2, 1, 'history', 2), (3, 1, 'history', 2);
          UPDATE transactions SET category_id = 2, categorized_by = 'user' WHERE id <= 2;",
    )
    .await;
    let body = read(&app).await;
    assert_eq!(body["recent"], json!({ "applied": 100, "changed": 2 }));
    assert_eq!(body["warning"], false);
    exec(&app, "UPDATE transactions SET category_id = 2 WHERE id = 3").await;
    assert_eq!(read(&app).await["warning"], true);
}
