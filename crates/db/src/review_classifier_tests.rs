//! The classifier's suggestions in Review, and that it never does more than suggest.

use domain::classifier::train;
use domain::retrain_schedule::Trigger;

use super::*;
use crate::tests::migrated;
use crate::{
    Decision, LabelledRow, classifier_examples, rule_suggestions, run_pipeline, set_category,
    start_classifier_run, store_classifier,
};

const COFFEE: i64 = 1;
const FUEL: i64 = 2;
const NOW: &str = "2026-10-28T12:00:00Z";

/// Six coffees, fuel stops and books to learn from, with no payee. Waiting: 101 of the new payee
/// Roast Coffee, 102 with no payee, 103 of Demo Fuel, which has one past row, in Books.
async fn ledger() -> (tempfile::TempDir, SqlitePool) {
    let (dir, pool) = migrated().await;
    sqlx::raw_sql(
        r"INSERT INTO users (id, username, display_name, password_hash) VALUES (1, 'alex', 'Alex', 'x');
          INSERT INTO accounts (id, name, type, role) VALUES (1, 'Checking', 'checking', 'budgeted');
          INSERT INTO category_groups (id, name) VALUES (1, 'Out');
          INSERT INTO categories (id, group_id, name) VALUES (1, 1, 'Coffee'), (2, 1, 'Fuel'), (3, 1, 'Books');
          INSERT INTO payees (id, name) VALUES (1, 'Roast Coffee'), (2, 'Demo Fuel');
          WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 6)
          INSERT INTO transactions (account_id, date, amount_minor, raw_description, category_id, source, dedupe_key)
            SELECT 1, '2026-10-01', -450, 'DEMO COFFEE', 1, 'import', 'c' || i FROM n
            UNION ALL SELECT 1, '2026-10-01', -4500, 'DEMO FUEL', 2, 'import', 'f' || i FROM n
            UNION ALL SELECT 1, '2026-10-01', -1800, 'DEMO BOOKS', 3, 'import', 'b' || i FROM n;
          INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, payee_id,
              category_id, source, dedupe_key, needs_pipeline)
            VALUES (50, 1, '2026-10-01', -4500, 'X', 2, 3, 'import', 'h', 0),
                   (101, 1, '2026-10-02', -450, 'ROAST COFFEE', 1, NULL, 'import', '1', 1),
                   (102, 1, '2026-10-03', -4500, 'SOME FUEL', NULL, NULL, 'import', '2', 1),
                   (103, 1, '2026-10-04', -4500, 'DEMO FUEL', 2, NULL, 'import', '3', 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    (dir, pool)
}

async fn retrain(pool: &SqlitePool) {
    let rows = classifier_examples(pool).await.unwrap();
    let examples: Vec<_> = rows.iter().map(LabelledRow::example).collect();
    store(pool, &train(&examples, 1).unwrap().to_bytes()).await;
}

async fn store(pool: &SqlitePool, model: &[u8]) {
    let now = NOW.parse().unwrap();
    let run = start_classifier_run(pool, Trigger::Nightly, now)
        .await
        .unwrap();
    store_classifier(pool, run, Some(model), 1, now)
        .await
        .unwrap();
}

/// The categories suggested for each waiting row, and what suggests them.
async fn suggested(pool: &SqlitePool) -> Vec<(i64, Vec<(i64, SuggestedBy)>)> {
    review_inbox(pool, None, 50)
        .await
        .unwrap()
        .items
        .into_iter()
        .map(|item| {
            let of = |s: Suggestion| (s.category_id, s.by);
            (item.row.id, item.suggestions.into_iter().map(of).collect())
        })
        .collect()
}

async fn pick(pool: &SqlitePool, id: i64, category_id: i64) {
    let decision = Decision {
        category_id,
        user_id: 1,
        display_name: "Alex",
        at: NOW.parse().unwrap(),
    };
    set_category(pool, id, &decision).await.unwrap();
}

#[tokio::test]
async fn it_suggests_three_only_where_history_has_nothing() {
    let (_dir, pool) = ledger().await;
    let books = vec![(3, SuggestedBy::History)];
    assert_eq!(
        suggested(&pool).await,
        [(101, vec![]), (102, vec![]), (103, books.clone())],
        "no model yet"
    );

    retrain(&pool).await;
    let page = review_inbox(&pool, None, 50).await.unwrap();
    let [new_payee, no_payee, known] = &page.items[..] else {
        panic!("three rows wait");
    };
    for (item, best) in [(new_payee, COFFEE), (no_payee, FUEL)] {
        assert_eq!(item.suggestions.len(), 3);
        assert_eq!(item.suggestions[0].category_id, best);
        assert!(
            item.suggestions
                .is_sorted_by(|a, b| a.confidence >= b.confidence)
        );
        assert!((34..=100).contains(&item.suggestions[0].confidence));
        assert!(
            item.suggestions
                .iter()
                .all(|s| s.by == SuggestedBy::Classifier)
        );
    }
    assert_eq!(new_payee.suggestions[0].category, "Coffee");
    assert_eq!(known.suggestions.len(), 1);
    assert_eq!(known.suggestions[0].by, SuggestedBy::History);

    // One hidden since the retrain isn't offered, nor is a model the app can't read used.
    sqlx::query("UPDATE categories SET hidden = 1 WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    let after = suggested(&pool).await;
    assert_eq!(after[0].1.len(), 2);
    assert!(after[0].1.iter().all(|&(category, _)| category != COFFEE));
    store(&pool, b"from another version").await;
    assert_eq!(
        suggested(&pool).await,
        [(101, vec![]), (102, vec![]), (103, books)]
    );
}

#[tokio::test]
async fn it_never_categorizes_a_row() {
    let (_dir, pool) = ledger().await;
    retrain(&pool).await;
    let now = NOW.parse().unwrap();
    run_pipeline(&pool, now).await.unwrap();
    suggested(&pool).await;
    retrain(&pool).await;
    run_pipeline(&pool, now).await.unwrap();
    // 103 has a history, which may decide it; the classifier alone has something to say on these.
    let rows: Vec<(Option<i64>, Option<String>)> = sqlx::query_as(
        "SELECT category_id, categorized_by FROM transactions WHERE id IN (101, 102)",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows, [(None, None), (None, None)]);
    assert_eq!(suggested(&pool).await[0].1.len(), 3, "it still suggests");
}

#[tokio::test]
async fn picking_against_its_guess_is_kept_but_isnt_a_correction() {
    let (_dir, pool) = ledger().await;
    retrain(&pool).await;
    pick(&pool, 101, FUEL).await;
    pick(&pool, 103, FUEL).await;
    let kept: Vec<(i64, String)> = sqlx::query_as(
        "SELECT top_suggestion_id, top_suggestion_by FROM categorization_feedback ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        kept,
        [(COFFEE, "classifier".to_owned()), (3, "history".to_owned())]
    );

    // One real correction of the same payee: with the pick above it would be the second.
    sqlx::query(
        "INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, payee_id,
             category_id, categorized_by, source, dedupe_key)
         VALUES (104, 1, '2026-10-05', -450, 'ROAST COFFEE', 1, 1, 'history', 'import', '4')",
    )
    .execute(&pool)
    .await
    .unwrap();
    pick(&pool, 104, FUEL).await;
    assert!(rule_suggestions(&pool).await.unwrap().is_empty());
}
