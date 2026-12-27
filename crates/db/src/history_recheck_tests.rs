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
