use domain::categories::Name;
use domain::feed::SyncedRow;
use domain::{Date, Money};

use super::*;
use crate::tests::migrated;
use crate::{
    CategoryError, apply_synced_rows, delete_category, merge_payees, run_pipeline, transfers,
    undo_import, unmatch_transfer,
};

const CHECKING: i64 = 1;
const SAVINGS: i64 = 2;
/// Balances only: it never has rows.
const BROKERAGE: i64 = 3;
const GROCERIES: i64 = 1;
const GAS: i64 = 2;
const SHOP: i64 = 1;
const CLUB: i64 = 2;
const CAFE: i64 = 3;
const TRIP: i64 = 1;

fn date(text: &str) -> Date {
    text.parse().unwrap()
}

fn now() -> jiff::Timestamp {
    "2026-10-28T09:00:00Z".parse().unwrap()
}

async fn exec(pool: &SqlitePool, sql: &'static str) {
    sqlx::raw_sql(sql).execute(pool).await.unwrap();
}

/// Three accounts, two categories, a tag, and Demo Shop, whose history is Groceries. Demo Club is
/// always reviewed; Demo Cafe has no history.
async fn ledger() -> (tempfile::TempDir, SqlitePool) {
    let (dir, pool) = migrated().await;
    exec(
        &pool,
        "INSERT INTO users (id, username, display_name, password_hash)
           VALUES (1, 'alex', 'Alex', 'x');
         INSERT INTO accounts (id, name, type, role, has_transactions) VALUES
           (1, 'Checking', 'checking', 'budgeted', 1), (2, 'Savings', 'savings', 'budgeted', 1),
           (3, 'Brokerage', 'investment', 'tracking', 0);
         INSERT INTO category_groups (id, name) VALUES (1, 'Everyday');
         INSERT INTO categories (id, group_id, name) VALUES (1, 1, 'Groceries'), (2, 1, 'Gas');
         INSERT INTO payees (id, name, review_mode) VALUES
           (1, 'Demo Shop', 'auto'), (2, 'Demo Club', 'always'), (3, 'Demo Cafe', 'auto');
         INSERT INTO tags (id, name) VALUES (1, 'trip');
         INSERT INTO transactions (account_id, date, amount_minor, payee_id, raw_description,
             category_id, categorized_by, source, dedupe_key)
           VALUES (1, '2026-01-01', -1, 1, 'DEMO SHOP', 1, 'user', 'import', 'past');",
    )
    .await;
    (dir, pool)
}

async fn add(pool: &SqlitePool, name: &str, conditions: &[Condition], actions: &[Action]) -> i64 {
    let rule = NewRule {
        name: &Name::new(name).unwrap(),
        conditions,
        actions,
    };
    create_rule(pool, rule, 1).await.unwrap()
}

fn says(text: &str) -> Condition {
    Condition::DescriptionContains(text.to_owned())
}

fn row(id: &str, day: &str, amount: i64, payee: &str) -> SyncedRow {
    SyncedRow {
        external_id: id.to_owned(),
        date: date(day),
        amount: Money::from_minor(amount),
        pending: false,
        raw_description: payee.to_uppercase(),
        payee_text: payee.to_owned(),
    }
}

async fn sync(pool: &SqlitePool, account: i64, rows: &[SyncedRow]) {
    apply_synced_rows(pool, account, rows, date("2026-09-20"), now())
        .await
        .unwrap();
}

/// A new row called `payee` in checking.
async fn arrives(pool: &SqlitePool, id: &str, payee: &str) {
    sync(pool, CHECKING, &[row(id, "2026-10-20", -500, payee)]).await;
}

type Filed = (Option<i64>, Option<String>, Option<String>);

/// `(category, categorized_by, reason)` of the row with bank id `id`.
async fn filed(pool: &SqlitePool, id: &str) -> Filed {
    sqlx::query_as(
        "SELECT category_id, categorized_by, categorization_reason
         FROM transactions WHERE external_id = ?",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn is(category: Option<i64>, by: Option<&str>, reason: &str) -> Filed {
    (category, by.map(str::to_owned), Some(reason.to_owned()))
}

/// The payee and the number of tags of the row with bank id `id`.
async fn labels(pool: &SqlitePool, id: &str) -> (Option<i64>, i64) {
    sqlx::query_as(
        "SELECT payee_id, (SELECT count(*) FROM transaction_tags WHERE transaction_id = t.id)
         FROM transactions t WHERE external_id = ?",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn every_condition_and_action_reads_back_as_written() {
    let (_dir, pool) = ledger().await;
    let money = Money::from_minor;
    let conditions = [
        Condition::PayeeIs(SHOP),
        says("50% \"off\""),
        Condition::DescriptionMatches(Pattern::new(r"^shop\s\d+").unwrap()),
        Condition::AmountIs(money(-450)),
        Condition::AmountBetween(money(-900), money(100)),
        Condition::AmountDirection(Direction::In),
        Condition::AmountDirection(Direction::Out),
        Condition::AccountIs(CHECKING),
        Condition::BankCategoryIs("Gas".to_owned()),
        Condition::BankCategoryContains("fuel".to_owned()),
    ];
    let actions = [
        Action::SetCategory(GAS),
        Action::RenamePayee(CLUB),
        Action::SendToReview,
        Action::AddTag(TRIP),
        Action::MarkTransferTo(BROKERAGE),
    ];
    let id = add(&pool, "All of it", &conditions, &actions).await;
    let stored = rules(&pool).await.unwrap();
    let [StoredRule { rule, enabled }] = stored.as_slice() else {
        panic!("one rule");
    };
    assert!(enabled);
    assert_eq!((rule.id, rule.name.as_str()), (id, "All of it"));
    assert_eq!(format!("{:?}", rule.conditions), format!("{conditions:?}"));
    assert_eq!(rule.actions, actions);
}

#[tokio::test]
async fn a_rule_beats_history_until_it_s_disabled() {
    let (_dir, pool) = ledger().await;
    let id = add(
        &pool,
        "Fuel",
        &[Condition::PayeeIs(SHOP)],
        &[Action::SetCategory(GAS)],
    )
    .await;
    arrives(&pool, "ruled", "Demo Shop").await;
    assert_eq!(
        filed(&pool, "ruled").await,
        is(Some(GAS), Some("rule"), "rule: Fuel")
    );
    let edited: bool = sqlx::query_scalar(
        "SELECT updated_by IS NOT NULL OR updated_at <> created_at FROM transactions
         WHERE external_id = 'ruled'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!edited, "a rule's work isn't an edit");

    exec(
        &pool,
        "DELETE FROM transactions WHERE external_id = 'ruled'",
    )
    .await;
    assert!(set_rule_enabled(&pool, id, false).await.unwrap());
    arrives(&pool, "off", "Demo Shop").await;
    assert_eq!(
        filed(&pool, "off").await,
        is(Some(GROCERIES), Some("history"), "1 of 1 → Groceries")
    );
}

#[tokio::test]
async fn only_the_most_specific_match_applies() {
    let (_dir, pool) = ledger().await;
    let shop = Condition::PayeeIs(SHOP);
    let broad = std::slice::from_ref(&shop);
    add(&pool, "Broad", broad, &[Action::AddTag(TRIP)]).await;
    let narrow = [shop, Condition::AmountIs(Money::from_minor(-500))];
    add(&pool, "Narrow", &narrow, &[Action::SetCategory(GAS)]).await;
    arrives(&pool, "new", "Demo Shop").await;
    assert_eq!(
        filed(&pool, "new").await,
        is(Some(GAS), Some("rule"), "rule: Narrow")
    );
    assert_eq!(labels(&pool, "new").await, (Some(SHOP), 0));
}

#[tokio::test]
async fn a_rule_never_touches_what_a_person_set() {
    let (_dir, pool) = ledger().await;
    let shop = |id, amount| row(id, "2026-10-20", amount, "Demo Shop");
    sync(
        &pool,
        CHECKING,
        &[shop("set", -500), shop("labelled", -600)],
    )
    .await;
    let actions = [
        Action::SetCategory(GAS),
        Action::RenamePayee(CAFE),
        Action::AddTag(TRIP),
    ];
    add(&pool, "All shops", &[says("shop")], &actions).await;
    exec(
        &pool,
        "UPDATE transactions SET categorized_by = 'user', categorization_reason = 'Set by Alex',
           needs_pipeline = 1 WHERE external_id = 'set';
         UPDATE transactions SET category_id = NULL, categorized_by = NULL, payee_edited = 1,
           tags_edited = 1, needs_pipeline = 1 WHERE external_id = 'labelled'",
    )
    .await;
    run_pipeline(&pool, now()).await.unwrap();
    assert_eq!(
        filed(&pool, "set").await,
        is(Some(GROCERIES), Some("user"), "Set by Alex")
    );
    assert_eq!(labels(&pool, "set").await, (Some(SHOP), 0));
    // The category was the app's to give; the payee and tags weren't.
    assert_eq!(filed(&pool, "labelled").await.0, Some(GAS));
    assert_eq!(labels(&pool, "labelled").await, (Some(SHOP), 0));
}

#[tokio::test]
async fn a_rule_that_only_labels_passes_the_row_on_under_its_new_payee() {
    let (_dir, pool) = ledger().await;
    let label = |payee| [Action::RenamePayee(payee), Action::AddTag(TRIP)];
    add(&pool, "Kiosk", &[says("kiosk")], &label(SHOP)).await;
    add(&pool, "Stall", &[says("stall")], &label(CLUB)).await;
    let categorized = [Action::RenamePayee(CLUB), Action::SetCategory(GAS)];
    add(&pool, "Pump", &[says("pump")], &categorized).await;
    arrives(&pool, "kiosk", "Demo Kiosk").await;
    arrives(&pool, "stall", "Demo Stall").await;
    arrives(&pool, "pump", "Demo Pump").await;
    assert_eq!(
        filed(&pool, "kiosk").await,
        is(Some(GROCERIES), Some("history"), "1 of 1 → Groceries")
    );
    assert_eq!(labels(&pool, "kiosk").await, (Some(SHOP), 1));
    // Demo Club is always reviewed, however a row came to it.
    let waits = is(None, None, "always-review payee");
    assert_eq!(filed(&pool, "stall").await, waits);
    assert_eq!(labels(&pool, "stall").await, (Some(CLUB), 1));
    assert_eq!(filed(&pool, "pump").await, waits);
}

#[tokio::test]
async fn rows_wait_when_a_rule_a_payee_or_a_hidden_category_says_so() {
    let (_dir, pool) = ledger().await;
    add(
        &pool,
        "Look",
        &[Condition::PayeeIs(SHOP)],
        &[Action::SendToReview],
    )
    .await;
    let gas = [Action::SetCategory(GAS)];
    add(&pool, "Club gas", &[says("club")], &gas).await;
    add(&pool, "Cafe gas", &[says("cafe")], &gas).await;
    exec(&pool, "UPDATE categories SET hidden = 1 WHERE id = 2").await;
    arrives(&pool, "shop", "Demo Shop").await;
    arrives(&pool, "club", "Demo Club").await;
    arrives(&pool, "cafe", "Demo Cafe").await;
    assert_eq!(filed(&pool, "shop").await, is(None, None, "rule: Look"));
    assert_eq!(
        filed(&pool, "club").await,
        is(None, None, "always-review payee")
    );
    assert_eq!(
        filed(&pool, "cafe").await,
        is(
            None,
            None,
            "rule: Cafe gas, but its category is hidden: Gas"
        )
    );
}

#[tokio::test]
async fn a_row_with_no_payee_and_a_bank_category_can_match() {
    let (_dir, pool) = ledger().await;
    let fuel = Condition::BankCategoryIs("gas".to_owned());
    add(&pool, "Fuel", &[fuel], &[Action::SetCategory(GAS)]).await;
    exec(
        &pool,
        "INSERT INTO transactions (account_id, date, amount_minor, raw_description, bank_category,
             source, external_id, dedupe_key, needs_pipeline)
           VALUES (1, '2026-10-20', -5, 'X', 'Gas', 'import', 'fuel', 'a', 1),
                  (1, '2026-10-20', -6, 'X', NULL, 'import', 'bare', 'b', 1)",
    )
    .await;
    run_pipeline(&pool, now()).await.unwrap();
    assert_eq!(
        filed(&pool, "fuel").await,
        is(Some(GAS), Some("rule"), "rule: Fuel")
    );
    assert_eq!(filed(&pool, "bare").await, is(None, None, "no payee"));
}

#[tokio::test]
async fn a_rule_marks_a_transfer_that_unmatching_takes_back_for_good() {
    let (_dir, pool) = ledger().await;
    let mark = [Action::MarkTransferTo(BROKERAGE)];
    add(&pool, "Investing", &[says("invest")], &mark).await;
    arrives(&pool, "out", "Demo Invest").await;
    assert_eq!(
        filed(&pool, "out").await,
        is(None, Some("transfer"), "rule: Investing")
    );
    let listed = transfers(&pool).await.unwrap().matched;
    let [transfer] = listed.as_slice() else {
        panic!("one transfer");
    };
    assert_eq!(
        (
            transfer.from_account.as_str(),
            transfer.to_account.as_str(),
            transfer.to.is_none()
        ),
        ("Checking", "Brokerage", true)
    );
    unmatch_transfer(&pool, transfer.id, now()).await.unwrap();
    assert_eq!(filed(&pool, "out").await, is(None, None, "new payee"));
    assert_eq!(transfers(&pool).await.unwrap().matched, []);
}

#[tokio::test]
async fn a_rule_s_transfer_takes_its_other_side_when_it_comes_unless_rejected() {
    let (_dir, pool) = ledger().await;
    let mark = [Action::MarkTransferTo(SAVINGS)];
    add(&pool, "Saving", &[says("stash")], &mark).await;
    arrives(&pool, "out", "Demo Stash").await;
    sync(
        &pool,
        SAVINGS,
        &[row("in", "2026-10-22", 500, "Demo Credit")],
    )
    .await;
    let sides = async || -> Vec<(Option<String>, Option<String>, String)> {
        sqlx::query_as(
            "SELECT f.external_id, t.external_id, tr.matched_by FROM transfers tr
             LEFT JOIN transactions f ON f.id = tr.from_txn_id
             LEFT JOIN transactions t ON t.id = tr.to_txn_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let some = |id: &str| Some(id.to_owned());
    assert_eq!(sides().await, [(some("out"), some("in"), "rule".into())]);

    // The bank changes the amount: the pair comes apart, and the rule still says transfer.
    sync(
        &pool,
        SAVINGS,
        &[row("in", "2026-10-22", 700, "Demo Credit")],
    )
    .await;
    assert_eq!(sides().await, [(some("out"), None, "rule".into())]);
    assert_eq!(filed(&pool, "in").await, is(None, None, "new payee"));

    // A person said these two aren't one transfer.
    exec(
        &pool,
        "INSERT INTO rejected_transfers (from_txn_id, to_txn_id)
           SELECT o.id, i.id FROM transactions o, transactions i
           WHERE o.external_id = 'out' AND i.external_id = 'in';
         UPDATE transactions SET amount_minor = 500 WHERE external_id = 'in'",
    )
    .await;
    run_pipeline(&pool, now()).await.unwrap();
    assert_eq!(sides().await, [(some("out"), None, "rule".into())]);
}

#[tokio::test]
async fn two_new_rows_with_a_transfer_rule_each_make_one_transfer() {
    let (_dir, pool) = ledger().await;
    let stash = |account| [says("stash"), Condition::AccountIs(account)];
    let mark = |account| [Action::MarkTransferTo(account)];
    add(&pool, "Out", &stash(CHECKING), &mark(SAVINGS)).await;
    add(&pool, "In", &stash(SAVINGS), &mark(CHECKING)).await;
    // Naming the card's digits rules the pair out for detection, so both rows reach the rules.
    exec(
        &pool,
        "INSERT INTO accounts (id, name, type, role) VALUES (4, 'Card 0099', 'credit_card', 'budgeted');
         INSERT INTO transactions (account_id, date, amount_minor, raw_description, source,
             external_id, dedupe_key, needs_pipeline)
           VALUES (1, '2026-10-20', -500, 'STASH 0099', 'import', 'out', 'a', 1),
                  (2, '2026-10-20', 500, 'STASH', 'import', 'in', 'b', 1)",
    )
    .await;
    run_pipeline(&pool, now()).await.unwrap();
    let matched = transfers(&pool).await.unwrap().matched;
    let [transfer] = matched.as_slice() else {
        panic!("one transfer: {matched:?}");
    };
    assert!(transfer.from.is_some() && transfer.to.is_some());
}

#[tokio::test]
async fn a_category_a_rule_names_cant_be_deleted_even_when_it_s_disabled() {
    let (_dir, pool) = ledger().await;
    let id = add(&pool, "Fuel", &[says("x")], &[Action::SetCategory(GAS)]).await;
    set_rule_enabled(&pool, id, false).await.unwrap();
    let refused = delete_category(&pool, GAS).await.unwrap_err();
    assert!(matches!(refused, CategoryError::InUse), "{refused}");
    assert!(delete_rule(&pool, id).await.unwrap());
    delete_category(&pool, GAS).await.unwrap();
}

#[tokio::test]
async fn merging_a_payee_repoints_the_rules_that_name_it() {
    let (_dir, pool) = ledger().await;
    let gas = Action::SetCategory(GAS);
    add(&pool, "One", &[Condition::PayeeIs(CAFE)], &[gas]).await;
    add(&pool, "Two", &[says("z")], &[Action::RenamePayee(CAFE)]).await;
    // An account with the payee's id isn't the payee.
    add(&pool, "Three", &[Condition::AccountIs(CAFE)], &[gas]).await;
    merge_payees(&pool, CAFE, SHOP).await.unwrap();
    let mut named: Vec<String> = rules(&pool)
        .await
        .unwrap()
        .iter()
        .map(|s| format!("{:?} {:?}", s.rule.conditions, s.rule.actions))
        .collect();
    named.sort();
    assert_eq!(
        named,
        [
            "[AccountIs(3)] [SetCategory(2)]",
            "[DescriptionContains(\"z\")] [RenamePayee(1)]",
            "[PayeeIs(1)] [SetCategory(2)]",
        ]
    );
}

#[tokio::test]
async fn undoing_an_import_keeps_what_rules_name() {
    let (_dir, pool) = ledger().await;
    exec(
        &pool,
        "INSERT INTO import_batches (id, format, file_name, added, matched, skipped, imported_at)
           VALUES (9, 'actual', 'fake.zip', 2, 0, 0, '2026-10-28T09:00:00.000Z');
         INSERT INTO accounts (id, name, type, role, created_by_batch_id) VALUES
           (7, 'Named', 'cash', 'budgeted', 9), (8, 'Unnamed', 'cash', 'budgeted', 9);
         INSERT INTO payees (id, name, created_by_batch_id) VALUES (7, 'Named', 9), (8, 'Unnamed', 9);
         INSERT INTO tags (id, name) VALUES (7, 'named'), (8, 'unnamed');
         INSERT INTO transactions (id, account_id, date, amount_minor, payee_id, raw_description,
             source, dedupe_key, created_at, updated_at)
           VALUES (70, 7, '2026-10-01', -5, 7, 'N', 'import', 'n', 'x', 'x'),
                  (80, 8, '2026-10-01', -6, 8, 'U', 'import', 'u', 'x', 'x');
         INSERT INTO transaction_tags (transaction_id, tag_id) VALUES (70, 7), (80, 8);
         INSERT INTO import_batch_rows (batch_id, transaction_id, outcome, import_ref)
           VALUES (9, 70, 'inserted', '1'), (9, 80, 'inserted', '2');",
    )
    .await;
    let conditions = [Condition::PayeeIs(7), Condition::AccountIs(7)];
    add(&pool, "Named", &conditions, &[Action::AddTag(7)]).await;
    undo_import(&pool, 9, false, now()).await.unwrap();
    for table in ["accounts", "payees", "tags"] {
        let left: Vec<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT id FROM {table} WHERE id >= 7"
        )))
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(left, [7], "{table}");
    }
}

#[tokio::test]
async fn a_rule_edited_into_nonsense_is_unreadable_not_ignored() {
    for (conditions, actions) in [
        ("[{\"field\":\"memo\",\"op\":\"is\",\"value\":1}]", "[]"),
        (
            "[{\"field\":\"amount_minor\",\"op\":\"between\",\"value\":[1]}]",
            "[]",
        ),
        (
            "[{\"field\":\"amount_minor\",\"op\":\"sign\",\"value\":\"up\"}]",
            "[]",
        ),
        ("[]", "[{\"split\":1}]"),
        ("[]", "[{\"add_tag\":1,\"set_category\":1}]"),
        ("{}", "[]"),
    ] {
        let (_dir, pool) = ledger().await;
        sqlx::query("INSERT INTO rules (name, conditions, actions) VALUES ('Odd', ?, ?)")
            .bind(conditions)
            .bind(actions)
            .execute(&pool)
            .await
            .unwrap();
        let error = rules(&pool).await.unwrap_err();
        assert!(matches!(error, Error::Unreadable { .. }), "{error}");
    }
}
