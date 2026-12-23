use domain::manual::Details;

use super::*;
use crate::tests::migrated;

/// Rows 1 and 2 are the same payee's; 3 is a manual row.
async fn ledger() -> (tempfile::TempDir, SqlitePool) {
    let (dir, pool) = migrated().await;
    sqlx::query(
        r"INSERT INTO users (id, username, display_name, password_hash)
             VALUES (1, 'alex', 'Alex', 'x');
           INSERT INTO accounts (id, name, type, role) VALUES (1, 'Checking', 'checking', 'budgeted');
           INSERT INTO payees (id, name) VALUES (1, 'Corner Market');
           INSERT INTO tags (id, name) VALUES (1, 'trip');
           INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, payee_id,
               memo, source, dedupe_key)
             VALUES
             (1, 1, '2026-01-02', -1250, 'MKT', 1, 'from the bank', 'import', 'a'),
             (2, 1, '2026-01-03', -100, 'MKT', 1, NULL, 'import', 'b'),
             (3, 1, '2026-01-04', -300, 'Corner Market', 1, NULL, 'manual', 'c');
           INSERT INTO transaction_tags (transaction_id, tag_id) VALUES (1, 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    (dir, pool)
}

async fn edit(pool: &SqlitePool, id: i64, details: Details) -> bool {
    edit_transaction(
        pool,
        id,
        &details,
        1,
        "2026-03-01T12:00:00Z".parse().unwrap(),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn each_detail_changes_and_only_on_this_row() {
    let (_dir, pool) = ledger().await;
    let details = Details {
        payee: Some("Fake Bakery".to_owned()),
        memo: Some(String::new()),
        tags: Some(vec!["gift".to_owned()]),
        excluded: Some(true),
    };
    assert!(edit(&pool, 1, details).await);
    let detail = crate::transaction(&pool, 1).await.unwrap().unwrap();
    assert_eq!(detail.row.payee.as_deref(), Some("Fake Bakery"));
    assert_eq!(detail.memo, None);
    assert_eq!(detail.row.tags, ["gift"]);
    assert!(detail.excluded);
    assert_eq!(detail.row.raw_description, "MKT");
    let other = crate::transaction(&pool, 2).await.unwrap().unwrap();
    assert_eq!(other.row.payee.as_deref(), Some("Corner Market"));
    let flags: (bool, bool, Option<i64>) = sqlx::query_as(
        "SELECT memo_edited, tags_edited, updated_by FROM transactions WHERE id = 1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(flags, (true, true, Some(1)));
}

#[tokio::test]
async fn what_it_already_has_changes_nothing_and_an_unknown_id_is_false() {
    let (_dir, pool) = ledger().await;
    let same = Details {
        payee: Some("Corner Market".to_owned()),
        memo: Some("from the bank".to_owned()),
        tags: Some(vec!["trip".to_owned()]),
        excluded: Some(false),
    };
    assert!(edit(&pool, 1, same).await);
    let row: (bool, bool, Option<i64>) = sqlx::query_as(
        "SELECT memo_edited, tags_edited, updated_by FROM transactions WHERE id = 1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(row, (false, false, None));
    assert!(!edit(&pool, 99, Details::default()).await);
}

#[tokio::test]
async fn a_manual_rows_payee_stands_in_for_its_bank_text() {
    let (_dir, pool) = ledger().await;
    let details = Details {
        payee: Some(String::new()),
        ..Details::default()
    };
    edit(&pool, 3, details).await;
    let row = crate::transaction(&pool, 3).await.unwrap().unwrap().row;
    assert_eq!((row.payee, row.raw_description.as_str()), (None, ""));
}

/// `(payee_edited, memo_edited, tags_edited)` of row `id`.
async fn edited(pool: &SqlitePool, id: i64) -> (bool, bool, bool) {
    sqlx::query_as("SELECT payee_edited, memo_edited, tags_edited FROM transactions WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_name_that_finds_the_rows_own_payee_leaves_it_unedited() {
    let (_dir, pool) = ledger().await;
    let details = Details {
        payee: Some("Corner Market".to_owned()),
        ..Details::default()
    };
    edit(&pool, 1, details).await;
    assert_eq!(edited(&pool, 1).await, (false, false, false));
    let by: Option<i64> = sqlx::query_scalar("SELECT updated_by FROM transactions WHERE id = 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(by, None);
}

#[tokio::test]
async fn editing_a_manual_row_flags_only_what_changed_and_clears_no_flag() {
    let (_dir, pool) = ledger().await;
    sqlx::query(
        "INSERT INTO category_groups (id, name) VALUES (1, 'Food');
         INSERT INTO categories (id, group_id, name) VALUES (1, 1, 'Groceries');",
    )
    .execute(&pool)
    .await
    .unwrap();
    let entry = |payee: &str, memo: Option<&str>, tags: &[&str]| domain::manual::Entry {
        account_id: 1,
        date: "2026-01-04".parse().unwrap(),
        amount: domain::Money::from_minor(-400),
        payee: Some(payee.to_owned()),
        lands: domain::manual::Lands::Category(1),
        memo: memo.map(str::to_owned),
        tags: tags.iter().map(|&tag| tag.to_owned()).collect(),
    };
    let author = crate::Author {
        user_id: 1,
        display_name: "Alex",
        at: "2026-03-01T12:00:00Z".parse().unwrap(),
    };
    let save = async |entry: domain::manual::Entry| {
        crate::update_manual_transaction(&pool, 3, &entry, &author)
            .await
            .unwrap();
        edited(&pool, 3).await
    };
    // Only the amount changes.
    assert_eq!(
        save(entry("Corner Market", None, &[])).await,
        (false, false, false)
    );
    assert_eq!(
        save(entry("Corner Market", Some("lunch"), &[])).await,
        (false, true, false)
    );
    assert_eq!(
        save(entry("Fake Bakery", Some("lunch"), &["trip"])).await,
        (true, true, true)
    );
    // Nothing changes: the flags stay.
    assert_eq!(
        save(entry("Fake Bakery", Some("lunch"), &["trip"])).await,
        (true, true, true)
    );
}

#[tokio::test]
async fn typing_a_merged_payees_name_picks_the_kept_payee() {
    let (_dir, pool) = ledger().await;
    sqlx::query("INSERT INTO payees (id, name) VALUES (2, 'Old Market')")
        .execute(&pool)
        .await
        .unwrap();
    crate::merge_payees(&pool, 2, 1).await.unwrap();
    let old_name = || Details {
        payee: Some("Old Market".to_owned()),
        memo: None,
        tags: None,
        excluded: None,
    };
    // The row has the kept payee already, so nothing changes.
    assert!(edit(&pool, 1, old_name()).await);
    assert_eq!(edited(&pool, 1).await, (false, false, false));

    sqlx::query("UPDATE transactions SET payee_id = NULL WHERE id = 2")
        .execute(&pool)
        .await
        .unwrap();
    assert!(edit(&pool, 2, old_name()).await);
    let row = crate::transaction(&pool, 2).await.unwrap().unwrap().row;
    assert_eq!(row.payee.as_deref(), Some("Corner Market"));
}
