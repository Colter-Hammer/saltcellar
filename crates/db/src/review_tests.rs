use super::*;
use crate::tests::migrated;

/// Rows 1 to 3 wait in Review; every other one is a kind that never does. Demo Market has a
/// history of 3 Groceries, 1 Dining out, 1 in the hidden Old, 1 split.
async fn ledger() -> (tempfile::TempDir, SqlitePool) {
    let (dir, pool) = migrated().await;
    sqlx::raw_sql(
        r"INSERT INTO accounts (id, name, type, role) VALUES
            (1, 'Checking', 'checking', 'budgeted'), (2, 'Fund', 'investment', 'tracking');
          INSERT INTO category_groups (id, name) VALUES (1, 'Food');
          INSERT INTO categories (id, group_id, name, hidden)
            VALUES (1, 1, 'Groceries', 0), (2, 1, 'Dining out', 0), (3, 1, 'Old', 1);
          INSERT INTO payees (id, name, review_mode)
            VALUES (1, 'Demo Market', 'always'), (2, 'Demo Florist', 'auto');
          INSERT INTO import_batches (id, format, file_name, added, matched, skipped, undone_at)
            VALUES (1, 'actual', 'fake.zip', 1, 0, 0, NULL),
                   (2, 'actual', 'gone.zip', 1, 0, 0, '2026-10-29T10:00:00.000Z');
          INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, payee_id,
              category_id, categorization_reason, exclude_from_budget, review_quiet,
              awaiting_transfer_until, source, dedupe_key)
            VALUES
              (1, 1, '2026-10-03', -100, 'M', 1, NULL, 'always-review payee', 0, 0, NULL, 'import', '1'),
              (2, 1, '2026-10-01', -100, 'F', 2, NULL, 'new payee', 0, 0, NULL, 'import', '2'),
              (3, 1, '2026-10-01', -100, 'X', NULL, NULL, NULL, 0, 0, NULL, 'import', '3'),
              -- Never in Review: tracking, excluded, quiet, awaiting, split, transfer legs on each side, undecided.
              (11, 2, '2026-10-01', -100, 'X', NULL, NULL, NULL, 0, 0, NULL, 'import', '11'),
              (12, 1, '2026-10-01', -100, 'X', NULL, NULL, NULL, 1, 0, NULL, 'import', '12'),
              (13, 1, '2026-10-01', -100, 'X', NULL, NULL, NULL, 0, 1, NULL, 'import', '13'),
              (14, 1, '2026-10-01', -100, 'X', NULL, NULL, NULL, 0, 0, '2026-10-09', 'import', '14'),
              (15, 1, '2026-09-01', -100, 'M', 1, NULL, NULL, 0, 0, NULL, 'import', '15'),
              (16, 1, '2026-10-01', -100, 'X', NULL, NULL, NULL, 0, 0, NULL, 'import', '16'),
              (17, 1, '2026-10-01', -100, 'X', NULL, NULL, NULL, 0, 0, NULL, 'import', '17'),
              (18, 1, '2026-10-01', -100, 'X', NULL, NULL, NULL, 0, 0, NULL, 'import', '18'),
              (19, 1, '2026-10-01', 100, 'X', NULL, NULL, NULL, 0, 0, NULL, 'import', '19'),
              -- Categorized: Demo Market's history.
              (21, 1, '2026-08-01', -100, 'M', 1, 1, NULL, 0, 0, NULL, 'import', '21'),
              (22, 1, '2026-08-02', -100, 'M', 1, 1, NULL, 0, 0, NULL, 'import', '22'),
              (23, 1, '2026-08-03', -100, 'M', 1, 1, NULL, 0, 0, NULL, 'import', '23'),
              (24, 1, '2026-08-04', -100, 'M', 1, 2, NULL, 0, 0, NULL, 'import', '24'),
              (25, 1, '2026-08-05', -100, 'M', 1, 3, NULL, 0, 0, NULL, 'import', '25');
          INSERT INTO transaction_splits (transaction_id, category_id, amount_minor)
            VALUES (15, 1, -60), (15, 2, -40);
          INSERT INTO transfers (from_account_id, to_account_id, from_txn_id, matched_by, state)
            VALUES (1, 2, 16, 'auto', 'confirmed'), (1, 2, 17, 'auto', 'suggested');
          INSERT INTO transfers (from_account_id, to_account_id, to_txn_id, matched_by)
            VALUES (2, 1, 19, 'auto');
          INSERT INTO import_batch_rows (batch_id, transaction_id, outcome, import_ref, source_disposition)
            VALUES (1, 18, 'inserted', '18', 'undecided'), (2, 3, 'matched', '3', 'undecided'),
                   (1, 2, 'inserted', '2', 'uncategorized');",
    )
    .execute(&pool)
    .await
    .unwrap();
    (dir, pool)
}

fn ids(page: &ReviewPage) -> Vec<i64> {
    page.items.iter().map(|item| item.row.id).collect()
}

#[tokio::test]
async fn the_inbox_is_the_waiting_rows_oldest_first_and_the_count_agrees() {
    let (_dir, pool) = ledger().await;
    let page = review_inbox(&pool, None, 50).await.unwrap();
    assert_eq!(ids(&page), [2, 3, 1]);
    assert_eq!(page.next, None);
    assert_eq!(review_count(&pool).await.unwrap(), 3);
}

#[tokio::test]
async fn pages_follow_on() {
    let (_dir, pool) = ledger().await;
    let first = review_inbox(&pool, None, 1).await.unwrap();
    assert_eq!(ids(&first), [2]);
    let rest = review_inbox(&pool, first.next, 2).await.unwrap();
    assert_eq!(ids(&rest), [3, 1]);
    assert_eq!(rest.next, None);
}

#[tokio::test]
async fn a_row_says_why_and_suggests_its_payees_shown_categories() {
    let (_dir, pool) = ledger().await;
    let page = review_inbox(&pool, None, 50).await.unwrap();
    let [florist, nobody, market] = &page.items[..] else {
        panic!("three rows wait");
    };
    assert_eq!(market.reason.as_deref(), Some("always-review payee"));
    assert_eq!(market.review_mode, Some(ReviewMode::Always));
    let suggested = |category_id, category: &str, confidence| Suggestion {
        category_id,
        category: category.to_owned(),
        confidence,
        by: SuggestedBy::History,
    };
    assert_eq!(
        market.suggestions,
        [
            suggested(1, "Groceries", 50),
            suggested(2, "Dining out", 16)
        ]
    );
    assert_eq!(florist.review_mode, Some(ReviewMode::Auto));
    assert_eq!(florist.suggestions, []);
    assert_eq!((nobody.payee_id, nobody.review_mode), (None, None));
    assert_eq!(nobody.reason, None);
}

/// The badge asks on every screen: a big ledger with many waiting rows and splits stays quick.
#[tokio::test]
async fn counting_looks_splits_and_imports_up_by_the_row() {
    let (_dir, pool) = ledger().await;
    let plan: Vec<(i64, i64, i64, String)> =
        sqlx::query_as("EXPLAIN QUERY PLAN SELECT count(*) FROM v_review_inbox")
            .fetch_all(&pool)
            .await
            .unwrap();
    let steps: Vec<&str> = plan.iter().map(|step| step.3.as_str()).collect();
    for index in ["idx_splits_txn", "idx_import_rows_txn"] {
        assert!(steps.iter().any(|step| step.contains(index)), "{steps:?}");
    }
}
