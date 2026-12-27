use super::*;
use crate::sync_flags::Resolution;
use crate::tests::migrated;
use crate::{dropped_rows, resolve_sync_flag, restore_dropped};

const GAS: i64 = 1;
const FOOD: i64 = 2;
const STATION: i64 = 1;
const SHOP: i64 = 2;

async fn exec(pool: &SqlitePool, sql: &'static str) {
    sqlx::raw_sql(sql).execute(pool).await.unwrap();
}

async fn ledger() -> (tempfile::TempDir, SqlitePool) {
    let (dir, pool) = migrated().await;
    exec(
        &pool,
        "INSERT INTO users (id, username, display_name, password_hash)
           VALUES (1, 'alex', 'Alex', 'x');
         INSERT INTO accounts (id, name, type, role) VALUES (1, 'Checking', 'checking', 'budgeted'),
           (2, 'Savings', 'savings', 'budgeted');
         INSERT INTO category_groups (id, name) VALUES (1, 'Everyday');
         INSERT INTO categories (id, group_id, name) VALUES (1, 1, 'Gas'), (2, 1, 'Food');
         INSERT INTO payees (id, name) VALUES (1, 'Demo Station'), (2, 'Demo Shop');",
    )
    .await;
    (dir, pool)
}

/// A row of `payee` on that day of January, in `category`. Resolves to its id.
async fn row(pool: &SqlitePool, payee: i64, day: u8, category: Option<i64>) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO transactions (account_id, date, amount_minor, payee_id, raw_description,
             category_id, categorized_by, source, dedupe_key)
         VALUES (1, format('2026-01-%02d', ?1), -500, ?2, 'DEMO', ?3,
                 iif(?3 IS NULL, NULL, 'import'), 'import', hex(randomblob(8)))
         RETURNING id",
    )
    .bind(day)
    .bind(payee)
    .bind(category)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// `times` Gas rows of `payee`, one a day from the 10th.
async fn usual(pool: &SqlitePool, payee: i64, times: u8) {
    for day in 10..10 + times {
        row(pool, payee, day, Some(GAS)).await;
    }
}

async fn keep(pool: &SqlitePool, id: i64) {
    sqlx::query("INSERT INTO recheck_keeps (transaction_id, kept_by) VALUES (?, 1)")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
}

/// Each payee found: its id, usual rows, categorized rows and flagged ids.
async fn found(pool: &SqlitePool) -> Vec<(i64, usize, usize, Vec<i64>)> {
    history_recheck(pool)
        .await
        .unwrap()
        .into_iter()
        .map(|p| {
            assert_eq!(p.usual_category_id, GAS);
            let flagged = p.flagged.iter().map(|row| row.id).collect();
            (p.payee_id, p.usual_rows, p.categorized_rows, flagged)
        })
        .collect()
}

#[tokio::test]
async fn lists_the_slips_newest_first_by_date_and_changes_nothing() {
    let (_dir, pool) = ledger().await;
    // Entered newest first: the date says which is newer, not the id.
    let newer = row(&pool, STATION, 3, Some(FOOD)).await;
    let older = row(&pool, STATION, 2, Some(FOOD)).await;
    usual(&pool, STATION, 6).await;
    row(&pool, SHOP, 1, Some(FOOD)).await;
    usual(&pool, SHOP, 4).await;

    let payees = history_recheck(&pool).await.unwrap();
    assert_eq!(
        payees[0],
        PayeeRecheck {
            payee_id: STATION,
            payee: "Demo Station".to_owned(),
            usual_category_id: GAS,
            usual_rows: 6,
            categorized_rows: 8,
            flagged: vec![
                FlaggedRow {
                    id: newer,
                    date: "2026-01-03".parse().unwrap(),
                    amount: Money::from_minor(-500),
                    category_id: FOOD,
                },
                FlaggedRow {
                    id: older,
                    date: "2026-01-02".parse().unwrap(),
                    amount: Money::from_minor(-500),
                    category_id: FOOD,
                },
            ],
        }
    );
    assert_eq!(payees[1].payee_id, SHOP);
    assert_eq!(payees.len(), 2);
    let food: i64 = sqlx::query_scalar("SELECT count(*) FROM transactions WHERE category_id = 2")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(food, 3);
}

#[tokio::test]
async fn the_newest_rows_by_date_make_a_switch() {
    let (_dir, pool) = ledger().await;
    for day in [28, 27, 26] {
        row(&pool, STATION, day, Some(FOOD)).await;
    }
    usual(&pool, STATION, 9).await;
    assert_eq!(found(&pool).await, []);
}

#[tokio::test]
async fn uncategorized_and_split_rows_and_transfers_are_left_out() {
    let (_dir, pool) = ledger().await;
    let slip = row(&pool, STATION, 1, Some(FOOD)).await;
    let split = row(&pool, STATION, 2, None).await;
    row(&pool, STATION, 3, None).await;
    // A Transfer candidate entered by hand keeps its category.
    let out = row(&pool, STATION, 4, Some(FOOD)).await;
    let into = row(&pool, STATION, 5, Some(FOOD)).await;
    sqlx::query(
        "INSERT INTO transaction_splits (transaction_id, category_id, amount_minor)
         VALUES (?1, 1, -200), (?1, 2, -300)",
    )
    .bind(split)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO transfers (from_account_id, to_account_id, from_txn_id, to_txn_id,
             matched_by, state)
         VALUES (1, 2, ?, ?, 'auto', 'suggested')",
    )
    .bind(out)
    .bind(into)
    .execute(&pool)
    .await
    .unwrap();
    usual(&pool, STATION, 3).await;
    assert_eq!(found(&pool).await, [], "only 4 rows count");
    row(&pool, STATION, 20, Some(GAS)).await;
    assert_eq!(found(&pool).await, [(STATION, 4, 5, vec![slip])]);
}

#[tokio::test]
async fn a_kept_row_is_not_flagged_again() {
    let (_dir, pool) = ledger().await;
    let kept = row(&pool, STATION, 1, Some(FOOD)).await;
    let other = row(&pool, STATION, 2, Some(FOOD)).await;
    usual(&pool, STATION, 8).await;
    keep(&pool, kept).await;
    assert_eq!(found(&pool).await, [(STATION, 8, 10, vec![other])]);
    keep(&pool, other).await;
    assert_eq!(found(&pool).await, []);
}

#[tokio::test]
async fn a_hidden_category_is_never_proposed() {
    let (_dir, pool) = ledger().await;
    row(&pool, STATION, 1, Some(FOOD)).await;
    usual(&pool, STATION, 5).await;
    exec(&pool, "UPDATE categories SET hidden = 1 WHERE id = 1").await;
    assert_eq!(found(&pool).await, []);
    exec(
        &pool,
        "UPDATE categories SET hidden = 0; UPDATE category_groups SET hidden = 1",
    )
    .await;
    assert_eq!(found(&pool).await, []);
    exec(&pool, "UPDATE category_groups SET hidden = 0").await;
    assert_eq!(found(&pool).await.len(), 1);
}

#[tokio::test]
async fn a_keep_goes_to_the_row_a_merge_leaves() {
    let (_dir, pool) = ledger().await;
    let kept = row(&pool, STATION, 1, Some(FOOD)).await;
    let duplicate = row(&pool, STATION, 1, Some(FOOD)).await;
    usual(&pool, STATION, 8).await;
    keep(&pool, kept).await;
    sqlx::query(
        "UPDATE transactions SET sync_flag = 'possible_duplicate', possible_duplicate_of = ?
         WHERE id = ?",
    )
    .bind(kept)
    .bind(duplicate)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(found(&pool).await, [(STATION, 8, 10, vec![duplicate])]);
    let now = "2026-02-01T10:00:00Z".parse().unwrap();
    resolve_sync_flag(&pool, duplicate, Resolution::Merge, 1, now)
        .await
        .unwrap();
    assert_eq!(found(&pool).await, []);
}

#[tokio::test]
async fn a_keep_comes_back_with_a_dropped_row() {
    let (_dir, pool) = ledger().await;
    let kept = row(&pool, STATION, 1, Some(FOOD)).await;
    usual(&pool, STATION, 8).await;
    exec(&pool, "UPDATE transactions SET memo = 'mine' WHERE id = 1").await;
    keep(&pool, kept).await;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    crate::synced_rows::drop_row(&mut tx, kept, "2026-02-01T10:00:00.000Z")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let now = "2026-02-02T10:00:00Z".parse().unwrap();
    let dropped = dropped_rows(&pool, now).await.unwrap()[0].id;
    restore_dropped(&pool, dropped, 1, now).await.unwrap();
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM transactions WHERE payee_id = 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 9);
    assert_eq!(found(&pool).await, []);
}

const NOW: &str = "2026-02-01T10:00:00Z";

fn seen(id: i64) -> SeenSlip {
    SeenSlip {
        id,
        category_id: FOOD,
    }
}

fn to(category_id: i64) -> Decision<'static> {
    Decision {
        category_id,
        user_id: 1,
        display_name: "Alex",
        at: NOW.parse().unwrap(),
    }
}

/// Row `id`'s category, who set it, and why.
async fn filed(pool: &SqlitePool, id: i64) -> (i64, String, Option<String>) {
    sqlx::query_as(
        "SELECT category_id, categorized_by, categorization_reason FROM transactions WHERE id = ?",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn count(pool: &SqlitePool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

#[tokio::test]
async fn fixing_all_makes_them_the_persons_and_suggests_a_rule() {
    let (_dir, pool) = ledger().await;
    let slips = [
        row(&pool, STATION, 1, Some(FOOD)).await,
        row(&pool, STATION, 2, Some(FOOD)).await,
    ];
    usual(&pool, STATION, 8).await;
    let other = row(&pool, SHOP, 1, Some(FOOD)).await;
    usual(&pool, SHOP, 5).await;
    fix_slips(&pool, &slips.map(seen), &to(GAS)).await.unwrap();
    for id in slips {
        let by_alex = (GAS, "user".to_owned(), Some("Set by Alex".to_owned()));
        assert_eq!(filed(&pool, id).await, by_alex);
    }
    assert_eq!(filed(&pool, other).await.0, FOOD);
    assert_eq!(found(&pool).await, [(SHOP, 5, 6, vec![other])]);
    let feedback = "SELECT count(*) FROM categorization_feedback
         WHERE previous_category_id = 2 AND previous_by = 'import' AND final_category_id = 1";
    assert_eq!(count(&pool, feedback).await, 2);
    assert_eq!(count(&pool, "SELECT count(*) FROM recheck_keeps").await, 0);
    let suggested = crate::rule_suggestions(&pool).await.unwrap();
    assert_eq!(suggested.len(), 1);
    assert_eq!(suggested[0].payee_id, Some(STATION));
}

#[tokio::test]
async fn keeping_all_changes_no_row_and_never_flags_them_again() {
    let (_dir, pool) = ledger().await;
    let slips = [
        row(&pool, STATION, 1, Some(FOOD)).await,
        row(&pool, STATION, 2, Some(FOOD)).await,
    ];
    usual(&pool, STATION, 8).await;
    keep_slips(&pool, &slips.map(seen), 1, NOW.parse().unwrap())
        .await
        .unwrap();
    for id in slips {
        assert_eq!(filed(&pool, id).await, (FOOD, "import".to_owned(), None));
    }
    assert_eq!(found(&pool).await, []);
    let kept: Vec<(i64, i64, String)> =
        sqlx::query_as("SELECT transaction_id, kept_by, kept_at FROM recheck_keeps ORDER BY 1")
            .fetch_all(&pool)
            .await
            .unwrap();
    let at = "2026-02-01T10:00:00.000Z".to_owned();
    assert_eq!(kept, [(slips[0], 1, at.clone()), (slips[1], 1, at)]);
}

#[tokio::test]
async fn keeping_rows_that_an_amount_sets_apart_suggests_a_rule() {
    let (_dir, pool) = ledger().await;
    let slips = [
        row(&pool, STATION, 1, Some(FOOD)).await,
        row(&pool, STATION, 2, Some(FOOD)).await,
    ];
    usual(&pool, STATION, 8).await;
    exec(
        &pool,
        "UPDATE transactions SET amount_minor = -4000 - id WHERE category_id = 1",
    )
    .await;
    let now = NOW.parse().unwrap();
    // One isn't a pattern.
    keep_slips(&pool, &[seen(slips[0])], 1, now).await.unwrap();
    assert!(crate::rule_suggestions(&pool).await.unwrap().is_empty());
    keep_slips(&pool, &[seen(slips[1])], 1, now).await.unwrap();
    let suggested = crate::rule_suggestions(&pool).await.unwrap().remove(0);
    assert_eq!(suggested.trigger, "recheck_keep");
    assert_eq!(
        format!("{:?}", suggested.conditions),
        "[PayeeIs(1), AmountBetween(Money(-1999), Money(-1))]"
    );
    assert_eq!(format!("{:?}", suggested.actions), "[SetCategory(2)]");
}

#[tokio::test]
async fn one_by_one_leaves_the_rest_waiting() {
    let (_dir, pool) = ledger().await;
    let slips = [
        row(&pool, STATION, 1, Some(FOOD)).await,
        row(&pool, STATION, 2, Some(FOOD)).await,
        row(&pool, STATION, 3, Some(FOOD)).await,
    ];
    usual(&pool, STATION, 9).await;
    fix_slips(&pool, &[seen(slips[1])], &to(GAS)).await.unwrap();
    let left = vec![slips[2], slips[0]];
    assert_eq!(found(&pool).await, [(STATION, 10, 12, left)]);
    keep_slips(&pool, &[seen(slips[0])], 1, NOW.parse().unwrap())
        .await
        .unwrap();
    assert_eq!(found(&pool).await, [(STATION, 10, 12, vec![slips[2]])]);
}

#[tokio::test]
async fn nothing_changes_when_one_is_not_as_seen() {
    let (_dir, pool) = ledger().await;
    exec(
        &pool,
        "INSERT INTO categories (id, group_id, name) VALUES (3, 1, 'Fun')",
    )
    .await;
    let slip = row(&pool, STATION, 1, Some(FOOD)).await;
    let moved = row(&pool, STATION, 2, Some(3)).await;
    usual(&pool, STATION, 8).await;
    let fine = row(&pool, STATION, 20, Some(GAS)).await;
    let now = NOW.parse().unwrap();
    for other in [moved, fine, 999] {
        let rows = [seen(slip), seen(other)];
        let fixed = fix_slips(&pool, &rows, &to(GAS)).await;
        assert!(matches!(fixed, Err(RecheckError::Changed)), "{fixed:?}");
        let kept = keep_slips(&pool, &rows, 1, now).await;
        assert!(matches!(kept, Err(RecheckError::Changed)), "{kept:?}");
    }
    // Another category than the one proposed.
    let fixed = fix_slips(&pool, &[seen(slip)], &to(3)).await;
    assert!(matches!(fixed, Err(RecheckError::Changed)), "{fixed:?}");
    assert_eq!(filed(&pool, slip).await.0, FOOD);
    assert_eq!(count(&pool, "SELECT count(*) FROM recheck_keeps").await, 0);
    assert_eq!(found(&pool).await, [(STATION, 9, 11, vec![moved, slip])]);
}
