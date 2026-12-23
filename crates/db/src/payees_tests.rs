use super::*;
use crate::tests::set_up;
use crate::{payee_for_new_row, restore_dropped};

async fn run(pool: &SqlitePool, sql: &'static str) {
    sqlx::raw_sql(sql).execute(pool).await.unwrap();
}

async fn ids(pool: &SqlitePool, sql: &'static str) -> Vec<i64> {
    sqlx::query_scalar(sql).fetch_all(pool).await.unwrap()
}

/// Two payees, 1 kept and 2 to merge, each with a row and an alias; 3 is a newer look-alike of 2.
async fn ledger(pool: &SqlitePool) {
    run(
        pool,
        "INSERT INTO accounts (id, name, type, role, opening_balance_minor, opening_date)
           VALUES (1, 'Demo Checking', 'checking', 'budgeted', 0, '2026-06-01');
         INSERT INTO payees (id, name, review_mode) VALUES
           (1, 'Demo Cafe', 'never'), (2, 'Demo Cafe Downtown', 'always'),
           (3, 'Demo Cafe Uptown', 'auto');
         INSERT INTO payee_aliases (normalized_text, payee_id) VALUES
           ('demo cafe', 1), ('demo cafe downtown', 2), ('dcd', 2);
         INSERT INTO payee_look_alikes (payee_id, look_alike_id) VALUES (2, 1), (3, 2);
         INSERT INTO transactions (id, account_id, date, amount_minor, status, payee_id,
             raw_description, source, dedupe_key)
           VALUES (1, 1, '2026-06-02', -100, 'posted', 1, 'a', 'manual', 'a'),
                  (2, 1, '2026-06-03', -200, 'posted', 2, 'b', 'manual', 'b');
         INSERT INTO import_batches (id, account_id, format, file_name, added, matched, skipped)
           VALUES (1, 1, 'csv', 'demo.csv', 0, 1, 0);
         INSERT INTO import_batch_rows (batch_id, transaction_id, outcome, import_ref, prior_fields)
           VALUES (1, 1, 'matched', 'r1', '{\"payee_id\":2,\"filled_payee_id\":2,\"memo\":\"m\"}');",
    )
    .await;
}

#[tokio::test]
async fn a_merge_repoints_rows_aliases_and_stored_ids_and_removes_the_payee() {
    let (_dir, pool) = set_up().await;
    ledger(&pool).await;

    assert_eq!(merge_payees(&pool, 2, 1).await.unwrap(), 1);

    assert_eq!(
        ids(&pool, "SELECT payee_id FROM transactions").await,
        [1, 1]
    );
    assert_eq!(
        payee_aliases(&pool, 1).await.unwrap(),
        ["dcd", "demo cafe", "demo cafe downtown"]
    );
    assert_eq!(
        ids(&pool, "SELECT id FROM payees ORDER BY id").await,
        [1, 3]
    );
    assert_eq!(
        ids(
            &pool,
            "SELECT prior_fields ->> 'payee_id' FROM import_batch_rows
             UNION ALL SELECT prior_fields ->> 'filled_payee_id' FROM import_batch_rows"
        )
        .await,
        [1, 1]
    );
    let kept = &payees(&pool).await.unwrap()[0];
    assert_eq!(kept.review_mode, ReviewMode::Never);
    assert_eq!(kept.look_alikes, Vec::<i64>::new());
    // The newer payee that looked like the merged one now looks like the kept one.
    assert_eq!(payees(&pool).await.unwrap()[1].look_alikes, [1]);
}

#[tokio::test]
async fn the_merged_spelling_resolves_to_the_kept_payee() {
    let (_dir, pool) = set_up().await;
    ledger(&pool).await;
    merge_payees(&pool, 2, 1).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let from_bank = payee_for_new_row(&mut conn, "DEMO CAFE DOWNTOWN", None)
        .await
        .unwrap();
    let typed = payee_by_name(&mut conn, "Demo Cafe Downtown")
        .await
        .unwrap();
    assert_eq!((from_bank, typed), (1, Some(1)));
}

#[tokio::test]
async fn a_look_alike_is_offered_never_merged() {
    let (_dir, pool) = set_up().await;
    let mut conn = pool.acquire().await.unwrap();
    let first = payee_for_new_row(&mut conn, "DEMO BAKERY", None)
        .await
        .unwrap();
    let second = payee_for_new_row(&mut conn, "DEMO BAKERY NORTH", None)
        .await
        .unwrap();
    drop(conn);
    assert_ne!(first, second);
    let listed = payees(&pool).await.unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[1].look_alikes, [first]);
}

#[tokio::test]
async fn the_closest_look_alike_is_offered_first() {
    let (_dir, pool) = set_up().await;
    run(
        &pool,
        "INSERT INTO payees (id, name) VALUES
           (1, 'Maple Bakery'), (2, 'Maple Cafe'), (3, 'Maple Cafe Downtown');
         INSERT INTO payee_look_alikes (payee_id, look_alike_id) VALUES (3, 1), (3, 2);",
    )
    .await;
    assert_eq!(payees(&pool).await.unwrap()[2].look_alikes, [2, 1]);
}

#[tokio::test]
async fn a_dropped_row_comes_back_under_the_kept_payee() {
    let (_dir, pool) = set_up().await;
    ledger(&pool).await;
    run(
        &pool,
        "INSERT INTO dropped_transactions (id, account_id, snapshot, user_edited, dropped_at)
           VALUES (1, 1, '{\"transaction\":{\"id\":9,\"date\":\"2026-06-04\",\"amount_minor\":-5,
             \"status\":\"posted\",\"payee_id\":2,\"raw_description\":\"c\",\"source\":\"provider\",
             \"external_id\":\"x\",\"dedupe_key\":\"c\",\"exclude_from_budget\":0,
             \"created_at\":\"2026-06-04T00:00:00.000Z\",\"updated_at\":\"2026-06-04T00:00:00.000Z\"},
             \"splits\":[],\"tags\":[]}', 1, '2026-06-05T00:00:00.000Z')",
    )
    .await;
    merge_payees(&pool, 2, 1).await.unwrap();
    restore_dropped(&pool, 1, 1, "2026-06-06T00:00:00Z".parse().unwrap())
        .await
        .unwrap();
    assert_eq!(
        ids(
            &pool,
            "SELECT payee_id FROM transactions WHERE raw_description = 'c'"
        )
        .await,
        [1]
    );
}

#[tokio::test]
async fn a_merge_that_cant_be_done_changes_nothing() {
    let (_dir, pool) = set_up().await;
    ledger(&pool).await;
    assert!(matches!(
        merge_payees(&pool, 9, 1).await,
        Err(PayeeError::NotFound)
    ));
    assert!(matches!(
        merge_payees(&pool, 2, 9).await,
        Err(PayeeError::NoSuchKept)
    ));
    assert!(matches!(
        merge_payees(&pool, 2, 2).await,
        Err(PayeeError::SamePayee)
    ));
    assert_eq!(
        ids(&pool, "SELECT payee_id FROM transactions ORDER BY id").await,
        [1, 2]
    );
}

#[tokio::test]
async fn an_alias_is_stored_as_a_new_row_would_spell_it() {
    let (_dir, pool) = set_up().await;
    ledger(&pool).await;
    add_payee_alias(&pool, 1, "SQ *CORNER STALL #4")
        .await
        .unwrap();
    add_payee_alias(&pool, 1, "corner stall").await.unwrap();
    assert_eq!(
        payee_aliases(&pool, 1).await.unwrap(),
        ["corner stall", "demo cafe"]
    );
    assert!(matches!(
        add_payee_alias(&pool, 3, "Demo Cafe").await,
        Err(PayeeError::Taken(name)) if name == "Demo Cafe"
    ));
    assert!(matches!(
        add_payee_alias(&pool, 1, " #* ").await,
        Err(PayeeError::BlankSpelling)
    ));
    assert!(remove_payee_alias(&pool, 1, "corner stall").await.unwrap());
    assert!(!remove_payee_alias(&pool, 1, "corner stall").await.unwrap());
    assert!(matches!(
        payee_aliases(&pool, 9).await,
        Err(PayeeError::NotFound)
    ));
}

/// Bank text "FAKEPAY" is an alias of an unrelated payee.
async fn bank_text_owner(pool: &SqlitePool) {
    run(
        pool,
        "INSERT INTO payees (id, name) VALUES (1, 'Demo Grocer');
         INSERT INTO payee_aliases (normalized_text, payee_id) VALUES ('fakepay', 1);",
    )
    .await;
}

#[tokio::test]
async fn a_typed_name_doesnt_follow_another_payees_bank_alias() {
    let (_dir, pool) = set_up().await;
    bank_text_owner(&pool).await;
    let mut conn = pool.acquire().await.unwrap();
    assert_eq!(payee_by_name(&mut conn, "FakePay").await.unwrap(), None);
    // Bank rows still follow it.
    let bank = payee_for_new_row(&mut conn, "FAKEPAY", None).await.unwrap();
    assert_eq!(bank, 1);
}

#[tokio::test]
async fn a_merge_leaves_a_third_payees_bank_alias_and_still_keeps_the_name() {
    let (_dir, pool) = set_up().await;
    ledger(&pool).await;
    run(
        &pool,
        "UPDATE payee_aliases SET payee_id = 3 WHERE normalized_text = 'demo cafe downtown'",
    )
    .await;
    merge_payees(&pool, 2, 1).await.unwrap();
    assert_eq!(
        payee_aliases(&pool, 3).await.unwrap(),
        ["demo cafe downtown"]
    );
    let mut conn = pool.acquire().await.unwrap();
    assert_eq!(
        payee_by_name(&mut conn, "Demo Cafe Downtown")
            .await
            .unwrap(),
        Some(1)
    );
    let bank = payee_for_new_row(&mut conn, "DEMO CAFE DOWNTOWN", None)
        .await
        .unwrap();
    assert_eq!(bank, 3);
}

#[tokio::test]
async fn a_merged_name_follows_later_merges_until_its_spelling_is_removed() {
    let (_dir, pool) = set_up().await;
    ledger(&pool).await;
    merge_payees(&pool, 2, 1).await.unwrap();
    merge_payees(&pool, 1, 3).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    assert_eq!(
        payee_by_name(&mut conn, "demo cafe downtown")
            .await
            .unwrap(),
        Some(3)
    );
    drop(conn);
    assert!(
        remove_payee_alias(&pool, 3, "demo cafe downtown")
            .await
            .unwrap()
    );
    let mut conn = pool.acquire().await.unwrap();
    assert_eq!(
        payee_by_name(&mut conn, "Demo Cafe Downtown")
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn an_alias_of_only_numbers_is_blank() {
    let (_dir, pool) = set_up().await;
    ledger(&pool).await;
    for text in ["12345", "#99"] {
        assert!(
            matches!(
                add_payee_alias(&pool, 1, text).await,
                Err(PayeeError::BlankSpelling)
            ),
            "{text}"
        );
    }
}

#[tokio::test]
async fn a_merge_never_leaves_two_payees_suggesting_each_other() {
    let (_dir, pool) = set_up().await;
    run(
        &pool,
        "INSERT INTO payees (id, name) VALUES
           (1, 'Maple'), (2, 'Maple One'), (3, 'Maple Two'), (4, 'Maple Three');
         INSERT INTO payee_look_alikes (payee_id, look_alike_id) VALUES (3, 2), (4, 3);",
    )
    .await;
    // 3 looked like 2, which goes into the newer 4, which already looks like 3.
    merge_payees(&pool, 2, 4).await.unwrap();
    let listed = payees(&pool).await.unwrap();
    let of = |id| &listed.iter().find(|p| p.id == id).unwrap().look_alikes;
    assert_eq!(of(3), &Vec::<i64>::new());
    assert_eq!(of(4), &[3]);
}

#[tokio::test]
async fn a_merge_points_a_suggestion_at_the_older_payee() {
    let (_dir, pool) = set_up().await;
    run(
        &pool,
        "INSERT INTO payees (id, name) VALUES (1, 'Maple'), (2, 'Maple One'), (3, 'Maple Two');
         INSERT INTO payee_look_alikes (payee_id, look_alike_id) VALUES (2, 1);",
    )
    .await;
    // 2 looked like 1, which goes into the newer 3.
    merge_payees(&pool, 1, 3).await.unwrap();
    let listed = payees(&pool).await.unwrap();
    let of = |id| &listed.iter().find(|p| p.id == id).unwrap().look_alikes;
    assert_eq!(of(2), &Vec::<i64>::new());
    assert_eq!(of(3), &[2]);
}
