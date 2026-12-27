use super::*;
use crate::tests::migrated;

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

#[tokio::test]
async fn it_learns_only_from_rows_with_one_shown_category() {
    let (_dir, pool) = migrated().await;
    sqlx::raw_sql(
        r"INSERT INTO accounts (id, name, type, role) VALUES
            (1, 'Checking', 'checking', 'budgeted'), (2, 'Savings', 'savings', 'budgeted');
          INSERT INTO category_groups (id, name, hidden) VALUES (1, 'Food', 0), (2, 'Gone', 1);
          INSERT INTO categories (id, group_id, name, hidden) VALUES
            (1, 1, 'Groceries', 0), (2, 1, 'Old', 1), (3, 2, 'In a hidden group', 0);
          INSERT INTO payees (id, name) VALUES (1, 'Demo Market');
          INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, payee_id,
              category_id, source, dedupe_key)
            VALUES (1, 1, '2026-10-02', -1250, 'DEMO MKT 7', 1, 1, 'import', '1'),
                   (2, 1, '2026-10-01', -300, 'NO PAYEE', NULL, 1, 'import', '2'),
                   (3, 1, '2026-10-01', -300, 'WAITING', 1, NULL, 'import', '3'),
                   (4, 1, '2026-10-01', -300, 'HIDDEN', 1, 2, 'import', '4'),
                   (5, 1, '2026-10-01', -300, 'HIDDEN GROUP', 1, 3, 'import', '5'),
                   (6, 1, '2026-10-01', -300, 'SPLIT', 1, 1, 'import', '6'),
                   (7, 1, '2026-10-01', -300, 'OUT', 1, 1, 'manual', '7'),
                   (8, 2, '2026-10-01', 300, 'IN', 1, 1, 'manual', '8');
          INSERT INTO transaction_splits (transaction_id, category_id, amount_minor)
            VALUES (6, 1, -100), (6, 2, -200);
          INSERT INTO transfers (from_account_id, to_account_id, from_txn_id, to_txn_id, matched_by, state)
            VALUES (1, 2, 7, 8, 'auto', 'suggested');",
    )
    .execute(&pool)
    .await
    .unwrap();
    let rows = classifier_examples(&pool).await.unwrap();
    let row = |payee, description, minor| Example {
        row: Row {
            payee,
            description,
            amount: Money::from_minor(minor),
        },
        category: 1,
    };
    assert_eq!(
        rows.iter().map(LabelledRow::example).collect::<Vec<_>>(),
        [
            row("Demo Market", "DEMO MKT 7", -1250),
            row("", "NO PAYEE", -300)
        ]
    );
}

#[tokio::test]
async fn a_new_model_replaces_the_old_and_too_little_data_leaves_none() {
    let (_dir, pool) = migrated().await;
    let now = at("2026-10-28T03:30:00Z");
    let run = start_classifier_run(&pool, Trigger::Nightly, now)
        .await
        .unwrap();
    for model in [&b"first"[..], b"second"] {
        store_classifier(&pool, run, Some(model), 9, now)
            .await
            .unwrap();
        assert_eq!(
            classifier_model(&pool).await.unwrap().as_deref(),
            Some(model)
        );
    }
    store_classifier(&pool, run, None, 0, now).await.unwrap();
    assert_eq!(classifier_model(&pool).await.unwrap(), None);
}

#[tokio::test]
async fn runs_left_open_are_interrupted_and_old_ones_forgotten() {
    let (_dir, pool) = migrated().await;
    let first = at("2026-07-01T03:30:00Z");
    start_classifier_run(&pool, Trigger::Nightly, first)
        .await
        .unwrap();
    end_interrupted_classifier_runs(&pool, first).await.unwrap();
    let codes = || async {
        sqlx::query_scalar::<_, Option<String>>(
            "SELECT error_code FROM classifier_runs ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    assert_eq!(codes().await, [Some("interrupted".to_owned())]);

    let later = first + RUNS_KEPT + SignedDuration::from_secs(1);
    start_classifier_run(&pool, Trigger::Review, later)
        .await
        .unwrap();
    assert_eq!(codes().await, [None]);
    assert_eq!(classifier_times(&pool).await.unwrap(), (Some(later), None));
}
