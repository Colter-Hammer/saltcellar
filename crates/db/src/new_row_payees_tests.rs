use std::collections::BTreeSet;

use domain::csv_import::FileRow;
use domain::feed::SyncedRow;
use domain::{Date, Money};
use jiff::Timestamp;

use super::*;
use crate::tests::set_up;
use crate::{CsvCommit, SqlitePool, apply_synced_rows, commit_csv_import};

fn date(text: &str) -> Date {
    let d: jiff::civil::Date = text.parse().unwrap();
    Date::from_ymd(d.year(), d.month(), d.day()).unwrap()
}

async fn account(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO accounts (name, type, role, opening_balance_minor, opening_date)
         VALUES ('Demo Checking', 'checking', 'budgeted', 100000, '2026-06-01') RETURNING id",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn payee_names(pool: &SqlitePool) -> Vec<String> {
    sqlx::query_scalar("SELECT name FROM payees ORDER BY name")
        .fetch_all(pool)
        .await
        .unwrap()
}

async fn row_payees(pool: &SqlitePool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT p.name FROM transactions t JOIN payees p ON p.id = t.payee_id ORDER BY t.id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn a_new_spelling_makes_one_payee_and_one_alias_and_the_same_one_reuses_them() {
    let (_dir, pool) = set_up().await;
    let mut conn = pool.acquire().await.unwrap();
    let first = payee_for_new_row(&mut conn, "SQ *DEMO CAFE #4 AUSTIN TX", None)
        .await
        .unwrap();
    let again = payee_for_new_row(&mut conn, "DEMO CAFE", Some("Demo Cafe"))
        .await
        .unwrap();
    drop(conn);

    assert_eq!(first, again);
    assert_eq!(payee_names(&pool).await, ["Demo Cafe"]);
    let aliases: Vec<String> = sqlx::query_scalar("SELECT normalized_text FROM payee_aliases")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(aliases, ["demo cafe"]);
}

#[tokio::test]
async fn a_household_payee_is_reused_never_replaced() {
    let (_dir, pool) = set_up().await;
    sqlx::query(
        "INSERT INTO payees (id, name, review_mode) VALUES (5, 'Corner Market', 'never'),
                                                          (6, 'Demo Cafe', 'always')",
    )
    .execute(&pool)
    .await
    .unwrap();
    // An alias the household has chosen wins over the spelling's own name.
    sqlx::query("INSERT INTO payee_aliases (normalized_text, payee_id) VALUES ('demo cafe', 5)")
        .execute(&pool)
        .await
        .unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let by_alias = payee_for_new_row(&mut conn, "DEMO CAFE #9", None)
        .await
        .unwrap();
    // A payee of exactly that name with no alias is reused and gains the alias.
    let by_name = payee_for_new_row(&mut conn, "Corner Market", None)
        .await
        .unwrap();
    drop(conn);

    assert_eq!((by_alias, by_name), (5, 5));
    assert_eq!(payee_names(&pool).await, ["Corner Market", "Demo Cafe"]);
    let mode: String = sqlx::query_scalar("SELECT review_mode FROM payees WHERE id = 6")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(mode, "always");
}

#[tokio::test]
async fn look_alikes_are_stored_for_a_new_payee_and_nothing_is_merged() {
    let (_dir, pool) = set_up().await;
    let mut conn = pool.acquire().await.unwrap();
    let cafe = payee_for_new_row(&mut conn, "Demo Cafe", None)
        .await
        .unwrap();
    let downtown = payee_for_new_row(&mut conn, "Demo Cafe Downtown", None)
        .await
        .unwrap();
    let other = payee_for_new_row(&mut conn, "Quarry Hardware", None)
        .await
        .unwrap();
    // A reused payee stores nothing new.
    payee_for_new_row(&mut conn, "Demo Cafe Downtown", None)
        .await
        .unwrap();
    drop(conn);

    let pairs: Vec<(i64, i64)> =
        sqlx::query_as("SELECT payee_id, look_alike_id FROM payee_look_alikes")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(pairs, [(downtown, cafe)]);
    assert_ne!(other, cafe);
    assert_eq!(payee_names(&pool).await.len(), 3);
}

#[tokio::test]
async fn sync_gives_new_rows_normalized_payees() {
    let (_dir, pool) = set_up().await;
    let account = account(&pool).await;
    let row = |id: &str, day: &str, text: &str, payee: &str| SyncedRow {
        external_id: id.to_owned(),
        date: date(day),
        amount: Money::from_minor(-1200),
        pending: false,
        raw_description: text.to_owned(),
        payee_text: payee.to_owned(),
    };
    let rows = [
        row(
            "T1",
            "2026-10-20",
            "DEMO CAFE",
            "SQ *DEMO CAFE #4 AUSTIN TX",
        ),
        row("T2", "2026-10-21", "DEMO CAFE", "Demo Cafe"),
        row("T3", "2026-10-22", "CHECK 1042", "CHECK 1042"),
    ];
    let now: Timestamp = "2026-10-28T09:00:00Z".parse().unwrap();
    apply_synced_rows(&pool, account, &rows, date("2026-09-28"), now)
        .await
        .unwrap();

    assert_eq!(row_payees(&pool).await, ["Demo Cafe", "Demo Cafe", "Check"]);
    assert_eq!(payee_names(&pool).await, ["Check", "Demo Cafe"]);
}

#[tokio::test]
async fn a_csv_import_gives_new_rows_normalized_payees() {
    let (_dir, pool) = set_up().await;
    let account = account(&pool).await;
    let file_row = |n: usize, day: &str, text: &str| FileRow {
        row: n,
        date: date(day),
        post_date: None,
        description: text.to_owned(),
        amount: Money::from_minor(-500),
        category: None,
        memo: None,
        import_ref: format!("ref-{n}"),
    };
    let keep = BTreeSet::new();
    commit_csv_import(
        &pool,
        CsvCommit {
            account_id: account,
            file_name: "demo.csv",
            header_signature: "sig",
            config: "{}",
            rows: vec![
                file_row(2, "2026-10-20", "TST* DEMO BAKERY 0042 AUSTIN TX"),
                file_row(3, "2026-10-21", "Demo Bakery"),
                file_row(4, "2026-10-22", "ATM WITHDRAWAL 1234"),
            ],
            keep: &keep,
            unreadable: 0,
            imported_by: 1,
            today: date("2026-10-28"),
        },
    )
    .await
    .unwrap();

    assert_eq!(
        row_payees(&pool).await,
        ["Demo Bakery", "Demo Bakery", "Cash Withdrawal"]
    );
    let aliases: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM payee_aliases")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(aliases, 2);
}
