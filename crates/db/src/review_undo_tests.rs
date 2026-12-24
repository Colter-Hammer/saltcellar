use domain::Money;

use super::*;
use crate::tests::migrated;
use crate::{Author, Decision, NewSplitLine, set_category, set_splits};

/// Row 1 waits in Review, last edited by Sam; row 2 is in Groceries already.
async fn ledger() -> (tempfile::TempDir, SqlitePool) {
    let (dir, pool) = migrated().await;
    sqlx::raw_sql(
        r"INSERT INTO users (id, username, display_name, password_hash)
            VALUES (1, 'alex', 'Alex', 'x'), (2, 'sam', 'Sam', 'x');
          INSERT INTO accounts (id, name, type, role) VALUES
            (1, 'Checking', 'checking', 'budgeted'), (2, 'Card', 'credit_card', 'budgeted');
          INSERT INTO category_groups (id, name) VALUES (1, 'Food');
          INSERT INTO categories (id, group_id, name)
            VALUES (1, 1, 'Groceries'), (2, 1, 'Dining out');
          INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, memo,
              category_id, categorized_by, categorization_reason, source, dedupe_key, updated_at,
              updated_by)
            VALUES
              (1, 1, '2026-01-02', -1000, 'MKT', 'mine', NULL, NULL, 'mixed history: 2 Groceries',
               'import', 'a', '2026-01-03T08:00:00.000Z', 2),
              (2, 1, '2026-01-02', -500, 'MKT', NULL, 1, 'history', '9 of 10', 'import', 'b',
               '2026-01-03T08:00:00.000Z', NULL);",
    )
    .execute(&pool)
    .await
    .unwrap();
    (dir, pool)
}

fn at(second: i64) -> jiff::Timestamp {
    jiff::Timestamp::from_second(1_772_000_000 + second).unwrap()
}

async fn pick(pool: &SqlitePool, id: i64, category_id: i64, user_id: i64, second: i64) {
    let decision = Decision {
        category_id,
        user_id,
        display_name: "Alex",
        at: at(second),
    };
    set_category(pool, id, &decision).await.unwrap();
}

async fn split(pool: &SqlitePool, id: i64, parts: &[(i64, i64)], second: i64) {
    let lines: Vec<NewSplitLine> = parts
        .iter()
        .map(|&(category_id, minor)| NewSplitLine {
            category_id,
            amount: Money::from_minor(minor),
            memo: None,
        })
        .collect();
    let author = Author {
        user_id: 1,
        display_name: "Alex",
        at: at(second),
    };
    set_splits(pool, id, &lines, &author).await.unwrap();
}

/// Everything an undo could touch, column by column: the rows, split lines, feedback and what's
/// kept for undoing.
async fn everything(pool: &SqlitePool) -> Vec<String> {
    let mut all = Vec::new();
    for table in [
        "transactions",
        "transaction_splits",
        "categorization_feedback",
        "review_undos",
    ] {
        let columns: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT name FROM pragma_table_info('{table}')"
        )))
        .fetch_all(pool)
        .await
        .unwrap();
        let rows: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT json_array({}) FROM {table} ORDER BY 1",
            columns.join(", ")
        )))
        .fetch_all(pool)
        .await
        .unwrap();
        all.extend(rows.into_iter().map(|row| format!("{table} {row}")));
    }
    all
}

#[tokio::test]
async fn undoing_a_pick_or_a_split_restores_everything_exactly() {
    let (_dir, pool) = ledger().await;
    let before = everything(&pool).await;
    assert_eq!(before.len(), 2, "{before:?}");

    pick(&pool, 1, 2, 1, 0).await;
    assert_ne!(everything(&pool).await, before);
    undo_review(&pool, 1, 1, at(100)).await.unwrap();
    assert_eq!(everything(&pool).await, before);

    split(&pool, 1, &[(1, -600), (2, -400)], 1).await;
    undo_review(&pool, 1, 1, at(100)).await.unwrap();
    assert_eq!(everything(&pool).await, before);

    // One line leaves it unsplit, in that category.
    split(&pool, 1, &[(1, -1000)], 2).await;
    undo_review(&pool, 1, 1, at(100)).await.unwrap();
    assert_eq!(everything(&pool).await, before);
}

#[tokio::test]
async fn what_cant_be_undone_is_refused_and_changes_nothing() {
    async fn refused(pool: &SqlitePool, id: i64, user_id: i64) {
        let before = everything(pool).await;
        let answer = undo_review(pool, id, user_id, at(100)).await;
        assert!(
            matches!(answer, Err(ReviewUndoError::CantUndo)),
            "{answer:?}"
        );
        assert_eq!(everything(pool).await, before);
    }
    let (_dir, pool) = ledger().await;
    let missing = undo_review(&pool, 99, 1, at(100)).await;
    assert!(
        matches!(missing, Err(ReviewUndoError::NotFound)),
        "{missing:?}"
    );
    // Nothing decided; then a correction, which never waited.
    refused(&pool, 1, 1).await;
    pick(&pool, 2, 2, 1, 0).await;
    refused(&pool, 2, 1).await;
    // Someone else's pick.
    pick(&pool, 1, 1, 1, 1).await;
    refused(&pool, 1, 2).await;
    // A leg of a transfer matched since.
    sqlx::query(
        "INSERT INTO transfers (from_account_id, to_account_id, from_txn_id, matched_by)
         VALUES (1, 2, 1, 'auto')",
    )
    .execute(&pool)
    .await
    .unwrap();
    refused(&pool, 1, 1).await;
    sqlx::query("DELETE FROM transfers")
        .execute(&pool)
        .await
        .unwrap();
    // Changed since.
    pick(&pool, 1, 2, 2, 2).await;
    refused(&pool, 1, 1).await;
}
