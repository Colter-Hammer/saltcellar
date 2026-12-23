//! Merging a possible duplicate keeps what a person set on only one of the two rows.

use super::*;
use crate::tests::migrated;

/// `(payee, memo, tags)` of the merged row 2, and whether each is flagged, after merging row 1
/// into it. `old` and `new` are the SQL that sets up rows 1 and 2.
async fn merged(old: &str, new: &str) -> ((Option<i64>, Option<String>, Vec<i64>), [bool; 3]) {
    let (_dir, pool) = migrated().await;
    sqlx::query(
        r"INSERT INTO users (id, username, display_name, password_hash)
             VALUES (1, 'alex', 'Alex', 'x');
           INSERT INTO accounts (id, name, type, role) VALUES (1, 'Checking', 'checking', 'budgeted');
           INSERT INTO payees (id, name) VALUES (1, 'Old Payee'), (2, 'New Payee');
           INSERT INTO tags (id, name) VALUES (1, 'old'), (2, 'new');
           INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, payee_id,
               memo, source, dedupe_key)
             VALUES (1, 1, '2026-01-02', -100, 'MKT', 1, 'old memo', 'import', 'a'),
                    (2, 1, '2026-01-02', -100, 'MKT', 2, 'new memo', 'import', 'b');
           UPDATE transactions SET sync_flag = 'possible_duplicate', possible_duplicate_of = 1
             WHERE id = 2;
           INSERT INTO transaction_tags (transaction_id, tag_id) VALUES (1, 1), (2, 2);",
    )
    .execute(&pool)
    .await
    .unwrap();
    for setup in [old, new] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(setup))
            .execute(&pool)
            .await
            .unwrap();
    }
    resolve_sync_flag(
        &pool,
        2,
        Resolution::Merge,
        1,
        "2026-03-01T12:00:00Z".parse().unwrap(),
    )
    .await
    .unwrap();
    let (payee, memo, payee_edited, memo_edited, tags_edited) = sqlx::query_as(
        "SELECT payee_id, memo, payee_edited, memo_edited, tags_edited
         FROM transactions WHERE id = 2",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let tags = sqlx::query_scalar(
        "SELECT tag_id FROM transaction_tags WHERE transaction_id = 2 ORDER BY tag_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    (
        (payee, memo, tags),
        [payee_edited, memo_edited, tags_edited],
    )
}

/// SQL giving row `id` the flags, with its payee, memo and tags cleared.
fn cleared(id: i64) -> String {
    format!(
        "UPDATE transactions SET payee_id = NULL, memo = NULL, payee_edited = 1, memo_edited = 1,
           tags_edited = 1 WHERE id = {id};
         DELETE FROM transaction_tags WHERE transaction_id = {id};"
    )
}

const FLAGGED: &str = "UPDATE transactions SET payee_edited = 1, memo_edited = 1, tags_edited = 1";

#[tokio::test]
async fn what_was_set_on_one_row_only_is_kept_even_cleared() {
    let empty = (None, None, Vec::new());
    for (old, new) in [(cleared(1), String::new()), (String::new(), cleared(2))] {
        assert_eq!(merged(&old, &new).await, (empty.clone(), [true; 3]));
    }
    let values = |payee, memo: &str, tag| (Some(payee), Some(memo.to_owned()), vec![tag]);
    assert_eq!(
        merged(&format!("{FLAGGED} WHERE id = 1"), "").await,
        (values(1, "old memo", 1), [true; 3])
    );
    assert_eq!(
        merged("", &format!("{FLAGGED} WHERE id = 2")).await,
        (values(2, "new memo", 2), [true; 3])
    );
}

#[tokio::test]
async fn with_both_or_neither_set_the_older_rows_values_win_and_tags_combine() {
    let both = (Some(1), Some("old memo".to_owned()), vec![1, 2]);
    assert_eq!(merged("", "").await, (both.clone(), [false; 3]));
    assert_eq!(merged(FLAGGED, "").await, (both, [true; 3]));
}
