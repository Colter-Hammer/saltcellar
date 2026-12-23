use super::*;
use crate::tests::migrated;
use crate::{SqlitePool, resolve_sync_flag};

const OLDER: i64 = 1;
const FLAGGED: i64 = 2;

/// Two accounts, two categories, a login, and a checking row flagged a possible duplicate of an
/// older one; `older` and `flagged` are each row's `categorized_by`. A `history`, `rule`,
/// `import` or `user` row has its own category (the older row Groceries, the flagged one Dining
/// out); a `transfer` row is a leg to the other account.
async fn pair(older: Option<&str>, flagged: Option<&str>) -> (tempfile::TempDir, SqlitePool) {
    let (dir, pool) = migrated().await;
    sqlx::raw_sql(
        r"INSERT INTO users (id, username, display_name, password_hash)
             VALUES (1, 'alex', 'Alex', 'x');
           INSERT INTO accounts (id, name, type, role)
             VALUES (1, 'Checking', 'checking', 'budgeted'), (2, 'Savings', 'savings', 'budgeted');
           INSERT INTO category_groups (id, name) VALUES (1, 'Food');
           INSERT INTO categories (id, group_id, name)
             VALUES (1, 1, 'Groceries'), (2, 1, 'Dining out');
           INSERT INTO transactions
               (id, account_id, date, amount_minor, raw_description, source, dedupe_key)
             VALUES (1, 1, '2026-10-20', -500, 'DEMO', 'provider', 'a'),
                    (2, 1, '2026-10-20', -500, 'DEMO', 'provider', 'b'),
                    (3, 2, '2026-10-20', 500, 'DEMO', 'provider', 'c');
           UPDATE transactions SET sync_flag = 'possible_duplicate', possible_duplicate_of = 1
             WHERE id = 2;",
    )
    .execute(&pool)
    .await
    .unwrap();
    for (id, category, by) in [(OLDER, 1_i64, older), (FLAGGED, 2, flagged)] {
        let category = by.filter(|by| *by != "transfer").map(|_| category);
        sqlx::query("UPDATE transactions SET category_id = ?, categorized_by = ? WHERE id = ?")
            .bind(category)
            .bind(by)
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        if by == Some("transfer") {
            sqlx::query(
                "INSERT INTO transfers
                   (from_account_id, to_account_id, from_txn_id, to_txn_id, matched_by, state)
                 VALUES (1, 2, ?, 3, 'import', 'confirmed')",
            )
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        }
    }
    (dir, pool)
}

async fn merged(pool: &SqlitePool) -> (Option<i64>, Option<String>) {
    resolve_sync_flag(
        pool,
        FLAGGED,
        Resolution::Merge,
        1,
        "2026-10-28T10:00:00Z".parse().unwrap(),
    )
    .await
    .unwrap();
    sqlx::query_as("SELECT category_id, categorized_by FROM transactions WHERE id = ?")
        .bind(FLAGGED)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn merging_replaces_the_survivor_s_category_only_with_one_that_outranks_it() {
    let (none, history, rule, import, user, transfer) = (
        None,
        Some("history"),
        Some("rule"),
        Some("import"),
        Some("user"),
        Some("transfer"),
    );
    // (the older row's, the flagged survivor's, whether the older one's replaces it)
    let cases = [
        (history, none, true),
        (history, history, true),
        (history, rule, true),
        (history, import, false),
        (history, user, false),
        (history, transfer, false),
        (rule, none, true),
        (rule, history, true),
        (rule, rule, true),
        (rule, import, false),
        (rule, user, false),
        (rule, transfer, false),
        (import, none, true),
        (import, history, true),
        (import, rule, true),
        (import, import, true),
        (import, user, false),
        (user, none, true),
        (user, history, true),
        (user, rule, true),
        (user, import, true),
        (user, user, true),
    ];
    for (older, flagged, replaces) in cases {
        let (_dir, pool) = pair(older, flagged).await;
        let expected = if replaces {
            (Some(1), older)
        } else {
            (flagged.filter(|by| *by != "transfer").map(|_| 2), flagged)
        };
        let (category, by) = merged(&pool).await;
        assert_eq!(
            (category, by.as_deref()),
            expected,
            "{older:?} into {flagged:?}"
        );
    }
}
