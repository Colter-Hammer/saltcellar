use std::collections::BTreeSet;

use domain::Money;
use domain::csv_import::FileRow;
use domain::feed::SyncedRow;

use super::*;
use crate::tests::migrated;
use crate::{CsvCommit, SqlitePool, apply_synced_rows, commit_csv_import};

const GROCERIES: i64 = 1;
const DINING: i64 = 2;

fn date(text: &str) -> domain::Date {
    let d: jiff::civil::Date = text.parse().unwrap();
    domain::Date::from_ymd(d.year(), d.month(), d.day()).unwrap()
}

/// An account, two categories and a login. Payees: each one's past rows are seeded by [`past`].
async fn ledger() -> (tempfile::TempDir, SqlitePool) {
    let (dir, pool) = migrated().await;
    sqlx::raw_sql(
        r"INSERT INTO users (id, username, display_name, password_hash)
             VALUES (1, 'alex', 'Alex', 'x');
           INSERT INTO accounts (id, name, type, role) VALUES (1, 'Checking', 'checking', 'budgeted');
           INSERT INTO category_groups (id, name) VALUES (1, 'Food');
           INSERT INTO categories (id, group_id, name)
             VALUES (1, 1, 'Groceries'), (2, 1, 'Dining out');",
    )
    .execute(&pool)
    .await
    .unwrap();
    (dir, pool)
}

/// One earlier row of the payee called `payee` (made if new) in `category`.
async fn past(pool: &SqlitePool, payee: &str, category: i64) {
    sqlx::query("INSERT INTO payees (name) VALUES (?) ON CONFLICT (name) DO NOTHING")
        .bind(payee)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO transactions (account_id, date, amount_minor, payee_id, raw_description,
             category_id, categorized_by, source, dedupe_key)
         SELECT 1, '2026-09-01', -100, id, name, ?, 'user', 'import', 'past'
         FROM payees WHERE name = ?",
    )
    .bind(category)
    .bind(payee)
    .execute(pool)
    .await
    .unwrap();
}

fn row(id: &str, payee: &str, pending: bool) -> SyncedRow {
    SyncedRow {
        external_id: id.to_owned(),
        date: date("2026-10-20"),
        amount: Money::from_minor(-575),
        pending,
        raw_description: payee.to_uppercase(),
        payee_text: payee.to_owned(),
    }
}

async fn sync(pool: &SqlitePool, rows: &[SyncedRow]) {
    apply_synced_rows(
        pool,
        1,
        rows,
        date("2026-09-28"),
        "2026-10-28T09:00:00Z".parse().unwrap(),
    )
    .await
    .unwrap();
}

/// `(category, categorized_by, reason)` of the row with bank id `id`.
async fn filed(pool: &SqlitePool, id: &str) -> (Option<i64>, Option<String>, Option<String>) {
    sqlx::query_as(
        "SELECT category_id, categorized_by, categorization_reason
         FROM transactions WHERE external_id = ?",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn by_history(category: i64, reason: &str) -> (Option<i64>, Option<String>, Option<String>) {
    (
        Some(category),
        Some("history".to_owned()),
        Some(reason.to_owned()),
    )
}

fn waiting(reason: &str) -> (Option<i64>, Option<String>, Option<String>) {
    (None, None, Some(reason.to_owned()))
}

#[tokio::test]
async fn a_synced_row_is_auto_applied_from_clean_history_and_others_wait_with_a_reason() {
    let (_dir, pool) = ledger().await;
    past(&pool, "Demo Market", GROCERIES).await;
    past(&pool, "Demo Bistro", DINING).await;
    past(&pool, "Demo Bistro", GROCERIES).await;
    past(&pool, "Demo Club", GROCERIES).await;
    past(&pool, "Demo Kiosk", DINING).await;
    past(&pool, "Demo Kiosk", DINING).await;
    past(&pool, "Demo Kiosk", GROCERIES).await;
    sqlx::raw_sql(
        "UPDATE payees SET review_mode = 'always' WHERE name = 'Demo Club';
         UPDATE payees SET review_mode = 'never' WHERE name = 'Demo Kiosk';",
    )
    .execute(&pool)
    .await
    .unwrap();

    sync(
        &pool,
        &[
            row("clean", "Demo Market", false),
            row("mixed", "Demo Bistro", false),
            row("new", "Demo Florist", false),
            row("always", "Demo Club", false),
            row("never", "Demo Kiosk", false),
        ],
    )
    .await;

    assert_eq!(
        filed(&pool, "clean").await,
        by_history(GROCERIES, "1 of 1 → Groceries")
    );
    assert_eq!(
        filed(&pool, "mixed").await,
        waiting("mixed history: 1 Groceries, 1 Dining out")
    );
    assert_eq!(filed(&pool, "new").await, waiting("new payee"));
    assert_eq!(filed(&pool, "always").await, waiting("always-review payee"));
    assert_eq!(
        filed(&pool, "never").await,
        by_history(DINING, "2 of 3 → Dining out")
    );
    // Auto-applying isn't an edit, so undo and drop don't count it as one.
    let edited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM transactions
         WHERE external_id IS NOT NULL AND (updated_by IS NOT NULL OR updated_at <> created_at)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(edited, 0);
}

#[tokio::test]
async fn a_hidden_usual_category_or_group_waits_and_keeps_its_votes() {
    for hide in [
        "UPDATE categories SET hidden = 1 WHERE id = 1",
        "UPDATE category_groups SET hidden = 1 WHERE id = 1",
    ] {
        let (_dir, pool) = ledger().await;
        past(&pool, "Demo Market", GROCERIES).await;
        past(&pool, "Demo Bistro", GROCERIES).await;
        past(&pool, "Demo Bistro", DINING).await;
        sqlx::raw_sql(hide).execute(&pool).await.unwrap();
        sync(
            &pool,
            &[
                row("usual", "Demo Market", false),
                row("corrected", "Demo Bistro", false),
            ],
        )
        .await;
        assert_eq!(
            filed(&pool, "usual").await,
            waiting("usual category is hidden: Groceries"),
            "{hide}"
        );
        // One correction doesn't make a clean history of what's left.
        assert!(
            filed(&pool, "corrected").await.0.is_none(),
            "{hide}: hidden votes stay in the tally"
        );
    }
}

#[tokio::test]
async fn no_usable_history_passes_the_row_on() {
    let (_dir, pool) = ledger().await;
    past(&pool, "Demo Market", GROCERIES).await;
    let payee_id: i64 = sqlx::query_scalar("SELECT id FROM payees WHERE name = 'Demo Market'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let mut conn = pool.acquire().await.unwrap();
    // Row 0 doesn't exist, so the payee's one past row is its history.
    let mut new = NewRow {
        id: 0,
        payee: Some((payee_id, ReviewMode::Auto)),
        account_id: 1,
        amount: Money::from_minor(-575),
        raw_description: String::new(),
        bank_category: None,
        may_transfer: true,
    };
    let rules = RuleSet::default();
    assert!(matches!(
        Step::History
            .run(&mut conn, &mut new, &rules)
            .await
            .unwrap(),
        ControlFlow::Break(Outcome::Apply { .. })
    ));
    new.payee = Some((0, ReviewMode::Auto));
    let ControlFlow::Continue(reason) = Step::History
        .run(&mut conn, &mut new, &rules)
        .await
        .unwrap()
    else {
        panic!("a payee with no history passes on");
    };
    assert_eq!(reason.as_deref(), Some("new payee"));
}

#[tokio::test]
async fn a_split_past_row_is_a_mixed_vote() {
    let (_dir, pool) = ledger().await;
    past(&pool, "Demo Market", GROCERIES).await;
    past(&pool, "Demo Market", GROCERIES).await;
    past(&pool, "Demo Market", GROCERIES).await;
    sqlx::raw_sql(
        "INSERT INTO transaction_splits (transaction_id, category_id, amount_minor)
           SELECT MIN(id), 1, -100 FROM transactions;
         UPDATE transactions SET category_id = NULL
           WHERE id = (SELECT MIN(id) FROM transactions);",
    )
    .execute(&pool)
    .await
    .unwrap();
    sync(&pool, &[row("next", "Demo Market", false)]).await;
    assert_eq!(filed(&pool, "next").await, waiting("often split: 1 of 3"));
}

#[tokio::test]
async fn a_pending_row_is_categorized_at_once_and_keeps_it_when_it_posts() {
    let (_dir, pool) = ledger().await;
    past(&pool, "Demo Market", GROCERIES).await;
    sync(&pool, &[row("pend", "Demo Market", true)]).await;
    let applied = by_history(GROCERIES, "1 of 1 → Groceries");
    assert_eq!(filed(&pool, "pend").await, applied);

    // Posting under a new id with a tip on top, after the history has turned mixed.
    past(&pool, "Demo Market", DINING).await;
    let posted = SyncedRow {
        amount: Money::from_minor(-690),
        ..row("posted", "Demo Market", false)
    };
    sync(&pool, &[posted]).await;
    assert_eq!(filed(&pool, "posted").await, applied);
}

#[tokio::test]
async fn a_category_a_person_set_is_never_overwritten() {
    let (_dir, pool) = ledger().await;
    past(&pool, "Demo Market", GROCERIES).await;
    sync(&pool, &[row("pend", "Demo Market", true)]).await;
    sqlx::query(
        "UPDATE transactions SET category_id = 2, categorized_by = 'user',
             categorization_reason = 'Set by Alex' WHERE external_id = 'pend'",
    )
    .execute(&pool)
    .await
    .unwrap();
    let set = (
        Some(DINING),
        Some("user".to_owned()),
        Some("Set by Alex".to_owned()),
    );

    sync(&pool, &[row("pend", "Demo Market", false)]).await;
    assert_eq!(filed(&pool, "pend").await, set);

    // Nor when the pipeline is run on the row itself.
    let id: i64 = sqlx::query_scalar("SELECT id FROM transactions WHERE external_id = 'pend'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let mut conn = pool.acquire().await.unwrap();
    categorize_new_row(&mut conn, id, &RuleSet::default(), true)
        .await
        .unwrap();
    drop(conn);
    assert_eq!(filed(&pool, "pend").await, set);
}

#[tokio::test]
async fn a_file_import_runs_the_pipeline_and_an_old_auto_applied_row_isn_t_quiet() {
    let (_dir, pool) = ledger().await;
    past(&pool, "Demo Market", GROCERIES).await;
    let file_row = |line: usize, day: &str, description: &str| FileRow {
        row: line,
        date: date(day),
        post_date: None,
        amount: Money::from_minor(-500),
        description: description.to_owned(),
        category: None,
        memo: None,
        import_ref: format!("ref-{line}"),
    };

    commit_csv_import(
        &pool,
        CsvCommit {
            account_id: 1,
            file_name: "demo.csv",
            header_signature: "sig",
            config: "{}",
            rows: vec![
                file_row(2, "2026-01-05", "Demo Market"),
                file_row(3, "2026-01-05", "Demo Florist"),
            ],
            keep: &BTreeSet::new(),
            unreadable: 0,
            imported_by: 1,
            today: date("2026-10-28"),
        },
    )
    .await
    .unwrap();

    let rows: Vec<(Option<String>, Option<String>, bool)> = sqlx::query_as(
        "SELECT categorized_by, categorization_reason, review_quiet
         FROM transactions WHERE dedupe_key <> 'past' ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        rows,
        [
            (
                Some("history".to_owned()),
                Some("1 of 1 → Groceries".to_owned()),
                false
            ),
            (None, Some("new payee".to_owned()), true),
        ]
    );
}
