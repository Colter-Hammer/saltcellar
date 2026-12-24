//! The leftover pass (docs/spec/m1-ledger-import.md#mapping): the pipeline, once, over the rows an
//! Actual import left uncategorized because Actual had no category for them, or because their
//! category was mapped to Transfer.
//!
//! It runs at the end of an import's commit, when every row's payee history is in, and at startup
//! for imports made before the app had a pipeline. A row it has seen carries a
//! `categorization_reason`, whatever came of it, so it never sees one twice *(agent)*.

use domain::Date;
use sqlx::SqliteConnection;

use crate::{Error, SqlitePool};

/// Runs the leftover pass over every import, and the pipeline over any other row waiting for it at
/// `now`, in one transaction; returns how many rows it saw.
///
/// # Errors
/// If the database fails or holds a value the app can't read; nothing is written then.
pub async fn categorize_leftovers(pool: &SqlitePool, now: jiff::Timestamp) -> Result<u64, Error> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let today = crate::pipeline::today(&mut tx, now).await?;
    let seen = run(&mut tx, today).await?;
    tx.commit().await?;
    Ok(seen)
}

/// The pass itself, oldest row first. Rows a person, a rule, a split or a transfer has settled
/// aren't leftovers. One still uncategorized, dated more than 90 days before its import, goes quiet:
/// out of Review, under **Imported, uncategorized**.
pub(crate) async fn run(tx: &mut SqliteConnection, today: Date) -> Result<u64, Error> {
    let rows = sqlx::query!(
        r#"SELECT t.id AS "id!: i64", max(t.date < date(b.imported_at, '-90 days')) AS "old!: bool"
           FROM import_batch_rows ib
           JOIN import_batches b ON b.id = ib.batch_id AND b.undone_at IS NULL
           JOIN transactions t ON t.id = ib.transaction_id
           WHERE ib.source_disposition IN ('uncategorized', 'transfer')
             AND t.category_id IS NULL AND t.categorized_by IS NULL
             AND t.categorization_reason IS NULL
             AND t.id IN (SELECT id FROM v_possible_legs)
           GROUP BY t.id"#
    )
    .fetch_all(&mut *tx)
    .await?;
    for row in rows {
        // A row the import matched gets its flag back when the import is undone.
        sqlx::query!(
            "UPDATE import_batch_rows
             SET prior_fields = json_set(prior_fields, '$.review_quiet',
                 (SELECT review_quiet FROM transactions WHERE id = ?1))
             WHERE transaction_id = ?1 AND outcome = 'matched' AND prior_fields IS NOT NULL",
            row.id
        )
        .execute(&mut *tx)
        .await?;
        // One the pipeline categorizes stops being quiet.
        sqlx::query!(
            "UPDATE transactions
             SET needs_pipeline = 1, review_quiet = max(review_quiet, ?1)
             WHERE id = ?2",
            row.old,
            row.id
        )
        .execute(&mut *tx)
        .await?;
    }
    crate::pipeline::run(tx, today).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::migrated;

    /// `(id, category, reason, quiet)` of every row, by id.
    async fn filed(pool: &SqlitePool) -> Vec<(i64, Option<i64>, Option<String>, bool)> {
        sqlx::query_as(
            "SELECT id, category_id, categorization_reason, review_quiet FROM transactions
             ORDER BY id",
        )
        .fetch_all(pool)
        .await
        .unwrap()
    }

    /// An import from before the pipeline. Rows 1 and 2 are Demo Market's history; 3 and 4 are its
    /// leftovers, one old; 5 and 6 a new payee's, one old; 7 has no payee; 8 is on Decide later,
    /// 9 marked Transfer; 10 belongs to an undone import; 11 was split by a person since.
    async fn imported() -> (tempfile::TempDir, SqlitePool) {
        let (dir, pool) = migrated().await;
        sqlx::raw_sql(
            r"INSERT INTO accounts (id, name, type, role) VALUES (1, 'Checking', 'checking', 'budgeted');
              INSERT INTO category_groups (id, name) VALUES (1, 'Food');
              INSERT INTO categories (id, group_id, name) VALUES (1, 1, 'Groceries');
              INSERT INTO payees (id, name) VALUES (1, 'Demo Market'), (2, 'Demo Florist');
              INSERT INTO import_batches (id, format, file_name, added, matched, skipped, imported_at, undone_at)
                VALUES (1, 'actual', 'fake.zip', 10, 0, 0, '2026-10-30T09:00:00.000Z', NULL),
                       (2, 'actual', 'fake.zip', 1, 0, 0, '2026-10-29T09:00:00.000Z', '2026-10-29T10:00:00.000Z');
              INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, payee_id,
                  category_id, categorized_by, categorization_reason, source, dedupe_key)
                VALUES (1, 1, '2026-01-01', -100, 'M', 1, 1, 'import', 'From Actual: Food', 'import', '1'),
                       (2, 1, '2026-10-01', -100, 'M', 1, 1, 'import', 'From Actual: Food', 'import', '2'),
                       (3, 1, '2026-02-01', -100, 'M', 1, NULL, NULL, NULL, 'import', '3'),
                       (4, 1, '2026-10-02', -100, 'M', 1, NULL, NULL, NULL, 'import', '4'),
                       (5, 1, '2026-07-31', -100, 'F', 2, NULL, NULL, NULL, 'import', '5'),
                       (6, 1, '2026-08-01', -100, 'F', 2, NULL, NULL, NULL, 'import', '6'),
                       (7, 1, '2026-10-03', -100, 'X', NULL, NULL, NULL, NULL, 'import', '7'),
                       (8, 1, '2026-10-04', -100, 'M', 1, NULL, NULL, NULL, 'import', '8'),
                       (9, 1, '2026-10-05', -100, 'M', 1, NULL, NULL, NULL, 'import', '9'),
                       (10, 1, '2026-10-06', -100, 'M', 1, NULL, NULL, NULL, 'import', '10'),
                       (11, 1, '2026-10-07', -100, 'S', NULL, NULL, NULL, NULL, 'import', '11');
              INSERT INTO transaction_splits (transaction_id, category_id, amount_minor)
                VALUES (11, 1, -60), (11, 1, -40);
              INSERT INTO import_batch_rows (batch_id, transaction_id, outcome, import_ref, source_disposition)
                VALUES (1, 1, 'inserted', '1', 'mapped'), (1, 2, 'inserted', '2', 'mapped'),
                       (1, 3, 'inserted', '3', 'uncategorized'), (1, 4, 'inserted', '4', 'uncategorized'),
                       (1, 5, 'inserted', '5', 'uncategorized'), (1, 6, 'inserted', '6', 'uncategorized'),
                       (1, 7, 'inserted', '7', 'uncategorized'), (1, 8, 'inserted', '8', 'undecided'),
                       (1, 9, 'inserted', '9', 'transfer'), (2, 10, 'inserted', '10', 'uncategorized'),
                       (1, 11, 'inserted', '11', 'uncategorized');",
        )
        .execute(&pool)
        .await
        .unwrap();
        (dir, pool)
    }

    #[tokio::test]
    async fn leftovers_run_the_pipeline_and_old_ones_still_waiting_go_quiet() {
        let (_dir, pool) = imported().await;
        assert_eq!(
            categorize_leftovers(&pool, "2026-10-30T12:00:00Z".parse().unwrap())
                .await
                .unwrap(),
            6
        );
        let said = |reason: &str| Some(reason.to_owned());
        assert_eq!(
            filed(&pool).await[2..],
            [
                (3, Some(1), said("2 of 2 → Groceries"), false),
                (4, Some(1), said("3 of 3 → Groceries"), false),
                // More than 90 days before the import, and exactly 90.
                (5, None, said("new payee"), true),
                (6, None, said("new payee"), false),
                (7, None, said("no payee"), false),
                (8, None, None, false),
                (
                    9,
                    None,
                    said("marked Transfer in Actual, with no other side found"),
                    false
                ),
                (10, None, None, false),
                (11, None, None, false),
            ]
        );
    }

    #[tokio::test]
    async fn a_second_pass_changes_nothing_even_with_new_history() {
        let (_dir, pool) = imported().await;
        categorize_leftovers(&pool, "2026-10-30T12:00:00Z".parse().unwrap())
            .await
            .unwrap();
        // The florist gets a history: the rows already seen keep waiting for a person.
        sqlx::query(
            "UPDATE transactions SET category_id = 1, categorized_by = 'user' WHERE id = 6",
        )
        .execute(&pool)
        .await
        .unwrap();
        let before = filed(&pool).await;
        assert_eq!(
            categorize_leftovers(&pool, "2026-10-30T12:00:00Z".parse().unwrap())
                .await
                .unwrap(),
            0
        );
        assert_eq!(filed(&pool).await, before);
    }
}
