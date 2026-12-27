use std::collections::BTreeMap;

use domain::categories::Name;
use domain::rules::Condition;

use super::*;
use crate::tests::migrated;
use crate::{NewRule, create_rule, set_rule_enabled};

const SAVINGS: i64 = 2;
const GROCERIES: i64 = 1;
const GAS: i64 = 2;
const HIDDEN: i64 = 3;
const SHOP: i64 = 1;
const CLUB: i64 = 2;
const TRIP: i64 = 1;

async fn exec(pool: &SqlitePool, sql: &'static str) {
    sqlx::raw_sql(sql).execute(pool).await.unwrap();
}

/// Two accounts, three categories (one hidden), a tag, and two payees: Demo Shop, and Demo Club,
/// which is always reviewed.
async fn ledger(rows: &'static str) -> (tempfile::TempDir, SqlitePool) {
    let (dir, pool) = migrated().await;
    exec(
        &pool,
        "INSERT INTO users (id, username, display_name, password_hash)
           VALUES (1, 'alex', 'Alex', 'x');
         INSERT INTO accounts (id, name, type, role, has_transactions) VALUES
           (1, 'Checking', 'checking', 'budgeted', 1), (2, 'Savings', 'savings', 'budgeted', 1);
         INSERT INTO category_groups (id, name) VALUES (1, 'Everyday');
         INSERT INTO categories (id, group_id, name, hidden) VALUES
           (1, 1, 'Groceries', 0), (2, 1, 'Gas', 0), (3, 1, 'Old', 1);
         INSERT INTO payees (id, name, review_mode) VALUES
           (1, 'Demo Shop', 'auto'), (2, 'Demo Club', 'always'), (3, 'Demo Kiosk', 'auto');
         INSERT INTO tags (id, name) VALUES (1, 'trip');",
    )
    .await;
    exec(&pool, rows).await;
    (dir, pool)
}

fn says(text: &str) -> Condition {
    Condition::DescriptionContains(text.to_owned())
}

async fn add(pool: &SqlitePool, name: &str, conditions: &[Condition], actions: &[Action]) -> i64 {
    let rule = NewRule {
        name: &Name::new(name).unwrap(),
        conditions,
        actions,
    };
    create_rule(pool, rule, 1).await.unwrap()
}

/// Everything a rule could change on each row, by id.
async fn rows(pool: &SqlitePool) -> BTreeMap<i64, String> {
    sqlx::query_as(
        "SELECT id, concat_ws('|', ifnull(category_id, '-'), ifnull(categorized_by, '-'),
             ifnull(categorization_reason, '-'), ifnull(payee_id, '-'), review_quiet,
             (SELECT count(*) FROM transaction_tags WHERE transaction_id = t.id),
             (SELECT count(*) FROM transfers WHERE t.id IN (from_txn_id, to_txn_id)),
             updated_at, ifnull(updated_by, '-'))
         FROM transactions t",
    )
    .fetch_all(pool)
    .await
    .unwrap()
    .into_iter()
    .collect()
}

/// Applies rule `id`: the ids of the rows it changed, having checked that the count offered, the
/// count resolved to and the rows changed agree, and that nothing is left to apply.
async fn apply_to_past(pool: &SqlitePool, id: i64) -> Vec<i64> {
    let before = rows(pool).await;
    let offered = count_past_matches(pool, id).await.unwrap();
    assert_eq!(rows(pool).await, before, "counting changes nothing");
    let applied = apply_rule_to_past(pool, id).await.unwrap();
    let after = rows(pool).await;
    let changed: Vec<i64> = before
        .iter()
        .filter(|(id, row)| after[id] != **row)
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(offered, applied);
    assert_eq!(applied, Some(changed.len() as u64), "{changed:?}");
    assert_eq!(count_past_matches(pool, id).await.unwrap(), Some(0));
    changed
}

/// `(category, categorized_by, reason, quiet)` of row `id`.
async fn filed(pool: &SqlitePool, id: i64) -> (Option<i64>, Option<String>, Option<String>, bool) {
    sqlx::query_as(
        "SELECT category_id, categorized_by, categorization_reason, review_quiet
         FROM transactions WHERE id = ?",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn is(
    category: Option<i64>,
    by: Option<&str>,
    reason: &str,
) -> (Option<i64>, Option<String>, Option<String>, bool) {
    let owned = str::to_owned;
    (category, by.map(owned), Some(owned(reason)), false)
}

#[tokio::test]
async fn it_changes_as_many_as_it_said_and_never_what_a_person_set() {
    let (_dir, pool) = ledger(
        "INSERT INTO transactions (id, account_id, date, amount_minor, payee_id, raw_description,
             category_id, categorized_by, review_quiet, needs_pipeline, awaiting_transfer_until,
             source, dedupe_key) VALUES
           (1, 1, '2020-01-01', -1, 1, 'FUEL', NULL, NULL, 1, 0, NULL, 'import', '1'),
           (2, 1, '2026-01-02', -1, 1, 'FUEL', 1, 'history', 0, 0, NULL, 'provider', '2'),
           (3, 1, '2026-01-03', -1, NULL, 'FUEL', 1, 'rule', 0, 0, NULL, 'provider', '3'),
           (4, 1, '2026-01-04', -1, 1, 'FUEL', 2, 'history', 0, 0, NULL, 'provider', '4'),
           (5, 1, '2026-01-05', -1, 1, 'OTHER', NULL, NULL, 0, 0, NULL, 'provider', '5'),
           (6, 1, '2026-01-06', -1, 2, 'FUEL', NULL, NULL, 0, 0, NULL, 'provider', '6'),
           (10, 1, '2026-01-10', -1, 1, 'FUEL', 1, 'user', 0, 0, NULL, 'provider', '10'),
           (11, 1, '2026-01-11', -1, 1, 'FUEL', 1, 'user', 0, 0, NULL, 'manual', '11'),
           (12, 1, '2026-01-12', -1, 1, 'FUEL', NULL, 'user', 0, 0, NULL, 'provider', '12'),
           (13, 1, '2026-01-13', -1, 1, 'FUEL', 1, 'import', 0, 0, NULL, 'import', '13'),
           (14, 1, '2026-01-14', -1, 1, 'FUEL', NULL, 'transfer', 0, 0, NULL, 'provider', '14'),
           (21, 1, '2026-01-20', -1, 1, 'FUEL', 1, 'history', 0, 0, NULL, 'provider', '21'),
           (22, 1, '2026-01-21', -1, 1, 'FUEL', NULL, NULL, 0, 0, NULL, 'provider', '22'),
           (15, 1, '2026-01-15', -7, 1, 'FUEL', NULL, NULL, 0, 0, NULL, 'provider', '15'),
           (16, 1, '2026-01-16', -1, 1, 'FUEL', NULL, NULL, 0, 0, NULL, 'import', '16'),
           (17, 1, '2026-01-17', -1, 1, 'FUEL', NULL, NULL, 0, 0, NULL, 'import', '17'),
           (18, 1, '2026-01-18', -1, 1, 'FUEL', NULL, NULL, 0, 1, NULL, 'provider', '18'),
           (19, 1, '2026-01-19', -1, 1, 'FUEL', NULL, NULL, 0, 0, '2026-02-01', 'provider', '19'),
           (20, 2, '2026-01-15', 7, NULL, 'X', NULL, NULL, 0, 0, NULL, 'provider', '20');
         INSERT INTO transaction_splits (transaction_id, category_id, amount_minor)
           VALUES (12, 1, -1);
         INSERT INTO recheck_keeps (transaction_id) VALUES (21), (22);
         INSERT INTO transfers (from_account_id, to_account_id, from_txn_id, to_txn_id, matched_by,
             state) VALUES (1, 2, 14, NULL, 'manual', 'confirmed'), (1, 2, 15, 20, 'auto', 'suggested');
         INSERT INTO import_batches (id, format, file_name, added, matched, skipped, imported_at)
           VALUES (9, 'actual', 'fake.zip', 2, 0, 0, '2026-01-20T09:00:00.000Z');
         INSERT INTO import_batch_rows (batch_id, transaction_id, outcome, import_ref,
             source_disposition)
           VALUES (9, 16, 'inserted', '1', 'undecided'), (9, 17, 'inserted', '2', 'transfer');",
    )
    .await;
    let actions = [Action::SetCategory(GAS), Action::AddTag(TRIP)];
    let id = add(&pool, "Fuel", &[says("fuel")], &actions).await;
    // 4 has the category but not the tag. 21's was kept in a re-check; 22's was too, but is gone.
    assert_eq!(apply_to_past(&pool, id).await, [1, 2, 3, 4, 22]);
    for id in [1, 2, 3, 4, 22] {
        let gas = is(Some(GAS), Some("rule"), "rule: Fuel");
        assert_eq!(filed(&pool, id).await, gas);
    }
    let edited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM transactions WHERE updated_by IS NOT NULL OR updated_at <> created_at",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(edited, 0, "a rule's work isn't an edit");
}

#[tokio::test]
async fn a_row_another_rule_takes_first_is_left_to_it() {
    let (_dir, pool) = ledger(
        "INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, source,
             dedupe_key) VALUES
           (1, 1, '2026-01-01', -1, 'FUEL', 'provider', '1'),
           (2, 1, '2026-01-02', -9, 'FUEL', 'provider', '2');",
    )
    .await;
    let gas = [Action::SetCategory(GAS)];
    let broad = add(&pool, "Broad", &[says("fuel")], &gas).await;
    let narrow = [says("fuel"), Condition::AmountIs(Money::from_minor(-9))];
    let first = add(&pool, "Narrow", &narrow, &gas).await;
    assert_eq!(count_past_matches(&pool, broad).await.unwrap(), Some(1));
    // Off, it takes nothing, and nothing is applied for it.
    set_rule_enabled(&pool, first, false).await.unwrap();
    assert_eq!(apply_to_past(&pool, first).await, [] as [i64; 0]);
    assert_eq!(apply_to_past(&pool, broad).await, [1, 2]);
    assert_eq!(count_past_matches(&pool, 99).await.unwrap(), None);
    assert_eq!(apply_rule_to_past(&pool, 99).await.unwrap(), None);
}

#[tokio::test]
async fn a_hidden_category_is_applied_to_nothing() {
    let (_dir, pool) = ledger(
        "INSERT INTO transactions (id, account_id, date, amount_minor, raw_description,
             category_id, categorized_by, source, dedupe_key)
           VALUES (1, 1, '2026-01-01', -1, 'FUEL', 1, 'history', 'provider', '1');",
    )
    .await;
    let actions = [Action::SetCategory(HIDDEN), Action::AddTag(TRIP)];
    let id = add(&pool, "Old", &[says("fuel")], &actions).await;
    assert_eq!(apply_to_past(&pool, id).await, [] as [i64; 0]);
}

#[tokio::test]
async fn sent_to_review_a_row_loses_its_category_and_isnt_quiet() {
    let (_dir, pool) = ledger(
        "INSERT INTO transactions (id, account_id, date, amount_minor, raw_description,
             category_id, categorized_by, review_quiet, source, dedupe_key) VALUES
           (1, 1, '2026-01-01', -1, 'FUEL', 1, 'history', 0, 'provider', '1'),
           (2, 1, '2020-01-01', -1, 'FUEL', NULL, NULL, 1, 'import', '2'),
           (3, 1, '2026-01-01', -1, 'FUEL', NULL, NULL, 0, 'provider', '3');",
    )
    .await;
    let id = add(&pool, "Look", &[says("fuel")], &[Action::SendToReview]).await;
    // 3 is in Review already.
    assert_eq!(apply_to_past(&pool, id).await, [1, 2]);
    assert_eq!(filed(&pool, 1).await, is(None, None, "rule: Look"));
    assert_eq!(filed(&pool, 2).await, is(None, None, "rule: Look"));
}

#[tokio::test]
async fn labels_leave_the_category_a_row_has_and_what_a_person_set() {
    let (_dir, pool) = ledger(
        "INSERT INTO transactions (id, account_id, date, amount_minor, payee_id, raw_description,
             category_id, categorized_by, payee_edited, tags_edited, source, dedupe_key) VALUES
           (1, 1, '2026-01-01', -1, 1, 'SHOP', 1, 'user', 0, 0, 'provider', '1'),
           (2, 1, '2026-01-02', -1, 3, 'KIOSK', 2, 'history', 0, 0, 'provider', '2'),
           (3, 1, '2026-01-03', -1, 3, 'KIOSK', NULL, NULL, 0, 0, 'provider', '3'),
           (4, 1, '2026-01-04', -1, 3, 'KIOSK', NULL, NULL, 1, 1, 'provider', '4'),
           (5, 1, '2026-01-05', -1, 3, 'STALL', 1, 'history', 0, 0, 'provider', '5');",
    )
    .await;
    let labels = [Action::RenamePayee(SHOP), Action::AddTag(TRIP)];
    let id = add(&pool, "Kiosk", &[says("kiosk")], &labels).await;
    assert_eq!(apply_to_past(&pool, id).await, [2, 3]);
    assert_eq!(filed(&pool, 2).await.0, Some(GAS));
    // As a new one would: the new payee's history, now 1 Groceries and 1 Gas.
    let mixed = "mixed history: 1 Groceries, 1 Gas";
    assert_eq!(filed(&pool, 3).await, is(None, None, mixed));

    // Demo Club is always reviewed, however a row comes to it.
    let club = [Action::RenamePayee(CLUB), Action::SetCategory(GROCERIES)];
    let id = add(&pool, "Stall", &[says("stall")], &club).await;
    assert_eq!(apply_to_past(&pool, id).await, [5]);
    let waits = is(None, None, "always-review payee");
    assert_eq!(filed(&pool, 5).await, waits);
}

#[tokio::test]
async fn transfers_take_their_other_side_and_never_a_rejected_one() {
    let (_dir, pool) = ledger(
        "INSERT INTO transactions (id, account_id, date, amount_minor, raw_description,
             category_id, categorized_by, source, dedupe_key) VALUES
           (1, 1, '2026-01-01', -5, 'STASH', 1, 'history', 'provider', '1'),
           (2, 1, '2026-02-01', -6, 'STASH', NULL, NULL, 'provider', '2'),
           (3, 1, '2026-03-01', -7, 'STASH', NULL, NULL, 'provider', '3'),
           (4, 2, '2026-01-02', 5, 'CREDIT', NULL, NULL, 'provider', '4'),
           (5, 2, '2026-02-02', 6, 'CREDIT', 1, 'user', 'provider', '5'),
           (6, 2, '2026-03-02', 7, 'CREDIT', NULL, NULL, 'provider', '6'),
           (7, 2, '2026-04-02', 8, 'STASH', NULL, NULL, 'provider', '7');
         INSERT INTO rejected_transfers (from_txn_id, to_txn_id) VALUES (3, 6);",
    )
    .await;
    let mark = [Action::MarkTransferTo(SAVINGS)];
    let id = add(&pool, "Saving", &[says("stash")], &mark).await;
    let user_set = filed(&pool, 5).await;
    // 7 is in Savings itself, and a person said 3 isn't a transfer. 4 is 1's other side.
    assert_eq!(count_past_matches(&pool, id).await.unwrap(), Some(2));
    assert_eq!(apply_rule_to_past(&pool, id).await.unwrap(), Some(2));
    assert_eq!(count_past_matches(&pool, id).await.unwrap(), Some(0));
    let transfers: Vec<(Option<i64>, Option<i64>, String)> =
        sqlx::query_as("SELECT from_txn_id, to_txn_id, matched_by FROM transfers ORDER BY 1")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        transfers,
        [
            (Some(1), Some(4), "rule".to_owned()),
            (Some(2), None, "rule".to_owned())
        ]
    );
    let marked = is(None, Some("transfer"), "rule: Saving");
    assert_eq!(filed(&pool, 1).await, marked);
    assert_eq!(filed(&pool, 5).await, user_set);
}
