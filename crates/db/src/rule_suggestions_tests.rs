use domain::categories::Name;

use super::*;
use crate::tests::migrated;
use crate::{
    Decision, create_rule, delete_bank_row, delete_category, delete_manual_transaction,
    edit_transaction, merge_payees, set_category, set_review_mode, undo_import, undo_review,
    update_category, update_group,
};

const COFFEE: i64 = 1;
const GAS: i64 = 2;
const FOOD: i64 = 3;
/// Reviewed when its history is mixed.
const STATION: i64 = 1;
/// Always reviewed.
const CLUB: i64 = 2;

async fn exec(pool: &SqlitePool, sql: &'static str) {
    sqlx::raw_sql(sql).execute(pool).await.unwrap();
}

async fn ledger() -> (tempfile::TempDir, SqlitePool) {
    let (dir, pool) = migrated().await;
    exec(
        &pool,
        "INSERT INTO users (id, username, display_name, password_hash)
           VALUES (1, 'alex', 'Alex', 'x');
         INSERT INTO accounts (id, name, type, role) VALUES (1, 'Checking', 'checking', 'budgeted');
         INSERT INTO category_groups (id, name) VALUES (1, 'Everyday');
         INSERT INTO categories (id, group_id, name)
           VALUES (1, 1, 'Coffee'), (2, 1, 'Gas'), (3, 1, 'Food');
         INSERT INTO payees (id, name, review_mode)
           VALUES (1, 'Demo Station', 'auto'), (2, 'Demo Club', 'always'),
                  (3, 'Demo Station 2', 'auto');",
    )
    .await;
    (dir, pool)
}

/// A new row of `payee`, in `category` by the history vote, or waiting. Resolves to its id.
async fn row(pool: &SqlitePool, payee: i64, amount: i64, category: Option<i64>) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO transactions (account_id, date, amount_minor, payee_id, raw_description,
             category_id, categorized_by, source, dedupe_key)
         VALUES (1, '2026-01-02', ?1, ?2, 'DEMO', ?3, iif(?3 IS NULL, NULL, 'history'), 'import',
                 hex(randomblob(8)))
         RETURNING id",
    )
    .bind(amount)
    .bind(payee)
    .bind(category)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn pick(pool: &SqlitePool, id: i64, category_id: i64) {
    let decision = Decision {
        category_id,
        user_id: 1,
        display_name: "Alex",
        at: "2026-03-01T12:00:00Z".parse().unwrap(),
    };
    set_category(pool, id, &decision).await.unwrap();
}

/// A row of `payee` the app put in `had`, corrected to `category`.
async fn correct(pool: &SqlitePool, payee: i64, had: i64, category: i64) -> i64 {
    let id = row(pool, payee, -500, Some(had)).await;
    pick(pool, id, category).await;
    id
}

/// A waiting row of `payee`, picked as `category`.
async fn review(pool: &SqlitePool, payee: i64, category: i64) -> i64 {
    let id = row(pool, payee, -500, None).await;
    pick(pool, id, category).await;
    id
}

/// `(trigger, conditions, actions)` of what's open, the last two as Rust writes them.
async fn open(pool: &SqlitePool) -> Vec<(String, String, String)> {
    rule_suggestions(pool)
        .await
        .unwrap()
        .into_iter()
        .map(|s| {
            let (conditions, actions) = (s.conditions, s.actions);
            (s.trigger, format!("{conditions:?}"), format!("{actions:?}"))
        })
        .collect()
}

fn whole_payee(trigger: &str, payee: i64, category: i64) -> (String, String, String) {
    (
        trigger.to_owned(),
        format!("[PayeeIs({payee})]"),
        format!("[SetCategory({category})]"),
    )
}

async fn dismiss_first(pool: &SqlitePool) {
    let id = rule_suggestions(pool).await.unwrap()[0].id;
    assert!(dismiss_rule_suggestion(pool, id).await.unwrap());
}

/// Rows, payees and rules: everything a suggestion could change if it were applied.
async fn applied_state(pool: &SqlitePool) -> (Vec<(i64, Option<i64>)>, Vec<String>, i64) {
    let rows = sqlx::query_as("SELECT id, category_id FROM transactions ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap();
    let modes = sqlx::query_scalar("SELECT review_mode FROM payees ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap();
    let rules = sqlx::query_scalar("SELECT count(*) FROM rules")
        .fetch_one(pool)
        .await
        .unwrap();
    (rows, modes, rules)
}

#[tokio::test]
async fn the_second_correction_to_a_category_suggests_a_rule() {
    let (_dir, pool) = ledger().await;
    correct(&pool, STATION, GAS, COFFEE).await;
    assert_eq!(open(&pool).await, []);
    correct(&pool, STATION, GAS, FOOD).await;
    assert_eq!(open(&pool).await, []);
    correct(&pool, 3, GAS, COFFEE).await;
    assert_eq!(open(&pool).await, [], "another payee's");
    correct(&pool, STATION, GAS, COFFEE).await;
    let suggested = [whole_payee("repeated_correction", STATION, COFFEE)];
    assert_eq!(open(&pool).await, suggested);
    correct(&pool, STATION, GAS, COFFEE).await;
    assert_eq!(open(&pool).await, suggested, "once");
}

#[tokio::test]
async fn one_transaction_corrected_twice_counts_once() {
    let (_dir, pool) = ledger().await;
    let id = correct(&pool, STATION, GAS, COFFEE).await;
    pick(&pool, id, GAS).await;
    pick(&pool, id, COFFEE).await;
    assert_eq!(open(&pool).await, []);
}

#[tokio::test]
async fn a_review_pick_is_a_correction_when_it_isnt_the_first_suggestion() {
    let (_dir, pool) = ledger().await;
    // New payee: nothing to correct.
    review(&pool, 3, FOOD).await;
    review(&pool, 3, FOOD).await;
    for category in [GAS, GAS, GAS, GAS, COFFEE] {
        row(&pool, STATION, -500, Some(category)).await;
    }
    review(&pool, STATION, GAS).await;
    review(&pool, STATION, GAS).await;
    review(&pool, STATION, COFFEE).await;
    assert_eq!(open(&pool).await, []);
    let last = review(&pool, STATION, COFFEE).await;
    let suggested = [whole_payee("repeated_correction", STATION, COFFEE)];
    assert_eq!(open(&pool).await, suggested);
    let shown: Vec<Option<i64>> =
        sqlx::query_scalar("SELECT top_suggestion_id FROM categorization_feedback ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    let gas = Some(GAS);
    assert_eq!(shown, [None, Some(FOOD), gas, gas, gas, gas]);

    // Taking the pick back takes its suggestion back.
    let now = "2026-03-01T12:01:00Z".parse().unwrap();
    undo_review(&pool, last, 1, now).await.unwrap();
    assert_eq!(open(&pool).await, []);
}

/// Demo Station's rows: coffee up to $5.00, gas from $30.00, one of them just picked.
async fn split_by_amount(pool: &SqlitePool) {
    for amount in [-300, -400, -500] {
        row(pool, STATION, amount, Some(COFFEE)).await;
    }
    for amount in [-3000, -4000] {
        row(pool, STATION, amount, Some(GAS)).await;
    }
    let last = row(pool, STATION, -5000, None).await;
    assert_eq!(open(pool).await, []);
    pick(pool, last, GAS).await;
}

fn under_20() -> (String, String, String) {
    (
        "amount_pattern".to_owned(),
        format!("[PayeeIs({STATION}), AmountBetween(Money(-1999), Money(-1))]"),
        format!("[SetCategory({COFFEE})]"),
    )
}

#[tokio::test]
async fn categories_that_split_cleanly_by_amount_suggest_a_rule_for_each_side() {
    let (_dir, pool) = ledger().await;
    split_by_amount(&pool).await;
    let rest = whole_payee("amount_pattern", STATION, GAS);
    assert_eq!(open(&pool).await, [under_20(), rest.clone()]);

    // The boundary moves with the rows; the suggestions stay the same ones.
    let ids = |all: Vec<RuleSuggestion>| all.iter().map(|s| s.id).collect::<Vec<_>>();
    let before = ids(rule_suggestions(&pool).await.unwrap());
    let waiting = row(&pool, STATION, -2400, None).await;
    pick(&pool, waiting, COFFEE).await;
    let moved = format!("[PayeeIs({STATION}), AmountBetween(Money(-2999), Money(-1))]");
    let now = open(&pool).await;
    assert_eq!(now[0].1, moved);
    assert_eq!(ids(rule_suggestions(&pool).await.unwrap()), before);

    // No longer clean.
    let waiting = row(&pool, STATION, -3500, None).await;
    pick(&pool, waiting, COFFEE).await;
    assert!(open(&pool).await.iter().all(|s| s.0 != "amount_pattern"));
}

#[tokio::test]
async fn dismissing_the_smaller_side_of_a_split_takes_the_rest_with_it() {
    let (_dir, pool) = ledger().await;
    split_by_amount(&pool).await;
    dismiss_first(&pool).await;
    assert_eq!(open(&pool).await, []);
    let waiting = row(&pool, STATION, -3500, None).await;
    pick(&pool, waiting, GAS).await;
    assert_eq!(open(&pool).await, []);

    let (_dir, pool) = ledger().await;
    split_by_amount(&pool).await;
    let rest = rule_suggestions(&pool).await.unwrap()[1].id;
    assert!(dismiss_rule_suggestion(&pool, rest).await.unwrap());
    assert_eq!(open(&pool).await, [under_20()]);
}

#[tokio::test]
async fn five_same_picks_in_a_row_suggest_a_rule_and_no_more_always_review() {
    let (_dir, pool) = ledger().await;
    review(&pool, CLUB, COFFEE).await;
    for _ in 0..4 {
        review(&pool, CLUB, GAS).await;
    }
    assert_eq!(open(&pool).await, []);
    review(&pool, CLUB, GAS).await;
    let suggested = [whole_payee("consistent_review_pick", CLUB, GAS)];
    assert_eq!(open(&pool).await, suggested);
    let all = rule_suggestions(&pool).await.unwrap();
    assert!(all[0].drops_always_review());
    assert_eq!(all[0].payee_id, Some(CLUB));

    review(&pool, CLUB, COFFEE).await;
    assert_eq!(open(&pool).await, [], "the run ended");
}

#[tokio::test]
async fn a_dismissed_suggestion_doesnt_come_back_for_the_same_trigger() {
    let (_dir, pool) = ledger().await;
    correct(&pool, STATION, GAS, COFFEE).await;
    correct(&pool, STATION, GAS, COFFEE).await;
    let id = rule_suggestions(&pool).await.unwrap()[0].id;
    assert!(dismiss_rule_suggestion(&pool, id).await.unwrap());
    assert!(!dismiss_rule_suggestion(&pool, id).await.unwrap(), "again");
    correct(&pool, STATION, GAS, COFFEE).await;
    assert_eq!(open(&pool).await, []);

    // Another category, or another trigger, is another suggestion.
    correct(&pool, STATION, GAS, FOOD).await;
    correct(&pool, STATION, GAS, FOOD).await;
    let food = whole_payee("repeated_correction", STATION, FOOD);
    assert_eq!(open(&pool).await, [food]);
    set_review_mode(&pool, STATION, ReviewMode::Always)
        .await
        .unwrap();
    for _ in 0..5 {
        review(&pool, STATION, COFFEE).await;
    }
    let coffee = whole_payee("consistent_review_pick", STATION, COFFEE);
    assert_eq!(open(&pool).await, [coffee]);
}

#[tokio::test]
async fn nothing_is_applied_without_acceptance() {
    let (_dir, pool) = ledger().await;
    correct(&pool, 3, GAS, COFFEE).await;
    let correction = row(&pool, 3, -500, Some(GAS)).await;
    for _ in 0..4 {
        review(&pool, CLUB, GAS).await;
    }
    let fifth = row(&pool, CLUB, -500, None).await;
    row(&pool, 3, -500, None).await;
    row(&pool, CLUB, -500, None).await;
    split_by_amount(&pool).await;
    let (mut rows, modes, rules) = applied_state(&pool).await;
    assert_eq!(rules, 0);

    pick(&pool, correction, COFFEE).await;
    pick(&pool, fifth, GAS).await;
    assert_eq!(open(&pool).await.len(), 4, "every trigger");
    // Only the picks themselves changed anything.
    for (id, category) in &mut rows {
        if *id == correction {
            *category = Some(COFFEE);
        } else if *id == fifth {
            *category = Some(GAS);
        }
    }
    assert_eq!(applied_state(&pool).await, (rows, modes, 0));
}

#[tokio::test]
async fn what_the_household_has_a_rule_for_or_accepted_isnt_suggested() {
    let (_dir, pool) = ledger().await;
    let name = Name::new("Coffee stop").unwrap();
    let range = Condition::AmountBetween(Money::from_minor(-900), Money::from_minor(-1));
    let add = async |conditions: &[Condition]| {
        let rule = NewRule {
            name: &name,
            conditions,
            actions: &[Action::SetCategory(COFFEE)],
        };
        create_rule(&pool, rule, 1).await.unwrap();
    };
    add(&[Condition::PayeeIs(STATION), range]).await;
    // Another boundary, but the household has one.
    split_by_amount(&pool).await;
    let rest = whole_payee("amount_pattern", STATION, GAS);
    assert_eq!(open(&pool).await, [rest]);
    // An amount rule isn't the whole payee's.
    correct(&pool, 3, GAS, COFFEE).await;
    add(&[Condition::PayeeIs(CLUB)]).await;
    correct(&pool, 3, GAS, COFFEE).await;
    assert_eq!(open(&pool).await.len(), 2, "another payee's rule");

    exec(&pool, "UPDATE rule_suggestions SET status = 'accepted'").await;
    correct(&pool, 3, GAS, COFFEE).await;
    assert_eq!(open(&pool).await, []);
}

#[tokio::test]
async fn a_hidden_category_isnt_suggested_and_a_deleted_one_takes_its_suggestions() {
    let (_dir, pool) = ledger().await;
    exec(&pool, "UPDATE categories SET hidden = 1 WHERE id = 1").await;
    split_by_amount(&pool).await;
    assert_eq!(open(&pool).await, [], "nor the rest of the split");

    let one = correct(&pool, 3, GAS, FOOD).await;
    let two = correct(&pool, 3, GAS, FOOD).await;
    assert_eq!(open(&pool).await.len(), 1);
    dismiss_first(&pool).await;
    pick(&pool, one, GAS).await;
    pick(&pool, two, GAS).await;
    delete_category(&pool, FOOD).await.unwrap();
    let left: i64 =
        sqlx::query_scalar("SELECT count(*) FROM rule_suggestions WHERE status = 'dismissed'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn a_review_setting_drops_the_suggestions_it_makes_pointless() {
    let (_dir, pool) = ledger().await;
    for _ in 0..5 {
        correct(&pool, STATION, GAS, COFFEE).await;
    }
    assert_eq!(open(&pool).await.len(), 1);
    set_review_mode(&pool, STATION, ReviewMode::Never)
        .await
        .unwrap();
    assert_eq!(open(&pool).await.len(), 1);
    // Five the same already, but the household just asked to review it.
    set_review_mode(&pool, STATION, ReviewMode::Always)
        .await
        .unwrap();
    assert_eq!(open(&pool).await, []);
    review(&pool, STATION, COFFEE).await;
    let coffee = whole_payee("consistent_review_pick", STATION, COFFEE);
    assert_eq!(open(&pool).await, [coffee]);
    set_review_mode(&pool, STATION, ReviewMode::Auto)
        .await
        .unwrap();
    assert_eq!(open(&pool).await, []);
}

#[tokio::test]
async fn merging_payees_moves_what_was_suggested_and_dismissed() {
    let (_dir, pool) = ledger().await;
    correct(&pool, 3, GAS, COFFEE).await;
    correct(&pool, 3, GAS, COFFEE).await;
    merge_payees(&pool, 3, STATION).await.unwrap();
    let moved = whole_payee("repeated_correction", STATION, COFFEE);
    assert_eq!(open(&pool).await, [moved]);

    let (_dir, pool) = ledger().await;
    correct(&pool, 3, GAS, COFFEE).await;
    correct(&pool, 3, GAS, COFFEE).await;
    dismiss_first(&pool).await;
    merge_payees(&pool, 3, STATION).await.unwrap();
    correct(&pool, STATION, GAS, COFFEE).await;
    assert_eq!(open(&pool).await, []);
}

#[tokio::test]
async fn another_category_is_suggested_when_the_last_one_was_dismissed() {
    let (_dir, pool) = ledger().await;
    correct(&pool, STATION, GAS, FOOD).await;
    correct(&pool, STATION, GAS, FOOD).await;
    dismiss_first(&pool).await;
    correct(&pool, STATION, GAS, COFFEE).await;
    correct(&pool, STATION, GAS, COFFEE).await;
    correct(&pool, STATION, GAS, FOOD).await;
    let coffee = whole_payee("repeated_correction", STATION, COFFEE);
    assert_eq!(open(&pool).await, std::slice::from_ref(&coffee));
    // At once, when both qualified already.
    correct(&pool, STATION, COFFEE, GAS).await;
    correct(&pool, STATION, COFFEE, GAS).await;
    assert_eq!(
        open(&pool).await,
        [whole_payee("repeated_correction", STATION, GAS)]
    );
    dismiss_first(&pool).await;
    assert_eq!(open(&pool).await, [coffee]);
    // Once that one is accepted, the payee has its rule.
    exec(
        &pool,
        "UPDATE rule_suggestions SET status = 'accepted' WHERE status = 'open'",
    )
    .await;
    correct(&pool, STATION, COFFEE, GAS).await;
    assert_eq!(open(&pool).await, []);
}

#[tokio::test]
async fn an_always_review_payee_with_the_rule_already_is_still_suggested_to_stop() {
    let (_dir, pool) = ledger().await;
    let rule = NewRule {
        name: &Name::new("Club").unwrap(),
        conditions: &[Condition::PayeeIs(CLUB)],
        actions: &[Action::SetCategory(GAS)],
    };
    create_rule(&pool, rule, 1).await.unwrap();
    for _ in 0..5 {
        review(&pool, CLUB, GAS).await;
    }
    let gas = whole_payee("consistent_review_pick", CLUB, GAS);
    assert_eq!(open(&pool).await, [gas]);
}

#[tokio::test]
async fn a_suggestion_goes_with_what_it_was_based_on() {
    async fn suggested() -> (tempfile::TempDir, SqlitePool, i64) {
        let (dir, pool) = ledger().await;
        correct(&pool, STATION, GAS, COFFEE).await;
        let id = correct(&pool, STATION, GAS, COFFEE).await;
        assert_eq!(open(&pool).await.len(), 1);
        (dir, pool, id)
    }
    let now = "2026-03-02T12:00:00Z".parse().unwrap();

    let (_dir, pool, id) = suggested().await;
    exec(&pool, "UPDATE transactions SET external_id = 'x' || id").await;
    delete_bank_row(&pool, id, 1, now).await.unwrap();
    assert_eq!(open(&pool).await, [], "a bank row deleted");

    let (_dir, pool, id) = suggested().await;
    exec(&pool, "UPDATE transactions SET source = 'manual'").await;
    delete_manual_transaction(&pool, id, now).await.unwrap();
    assert_eq!(open(&pool).await, [], "a manual row deleted");

    let (_dir, pool, _) = suggested().await;
    exec(
        &pool,
        "INSERT INTO import_batches (id, format, file_name, added, matched, skipped, imported_by)
           VALUES (1, 'actual', 'fake.zip', 2, 0, 0, 1);
         INSERT INTO import_batch_rows (batch_id, transaction_id, outcome, import_ref)
           SELECT 1, id, 'inserted', id FROM transactions;",
    )
    .await;
    // One the import didn't bring, so the payee stays.
    row(&pool, STATION, -500, Some(GAS)).await;
    undo_import(&pool, 1, true, now).await.unwrap();
    assert_eq!(open(&pool).await, [], "an import undone");

    let (_dir, pool, id) = suggested().await;
    let details = domain::manual::Details {
        payee: Some("Demo Club".to_owned()),
        memo: None,
        tags: None,
        excluded: None,
    };
    edit_transaction(&pool, id, &details, 1, now).await.unwrap();
    assert_eq!(open(&pool).await, [], "another payee");

    let (_dir, pool, _) = suggested().await;
    update_category(&pool, COFFEE, None, Some(true))
        .await
        .unwrap();
    assert_eq!(open(&pool).await, [], "the category hidden");

    let (_dir, pool, _) = suggested().await;
    update_group(&pool, 1, None, None, Some(true))
        .await
        .unwrap();
    assert_eq!(open(&pool).await, [], "its group hidden");
}

/// Accepts suggestion `id` as a rule putting `payee` in `category`.
async fn accept(pool: &SqlitePool, id: i64, payee: i64, category: i64) -> Result<i64, RuleError> {
    let rule = NewRule {
        name: &Name::new("Fake rule").unwrap(),
        conditions: &[Condition::PayeeIs(payee)],
        actions: &[Action::SetCategory(category)],
    };
    accept_rule_suggestion(pool, id, rule, 1).await
}

#[tokio::test]
async fn accepting_makes_the_rule_as_edited_and_settles_the_suggestion() {
    let (_dir, pool) = ledger().await;
    correct(&pool, STATION, GAS, COFFEE).await;
    correct(&pool, STATION, GAS, COFFEE).await;
    let id = rule_suggestions(&pool).await.unwrap()[0].id;

    // One that can't be made leaves the suggestion waiting.
    assert!(matches!(
        accept(&pool, id, STATION, 99).await,
        Err(RuleError::MissingInActions("category"))
    ));
    assert_eq!(open(&pool).await.len(), 1);

    let rule = accept(&pool, id, STATION, FOOD).await.unwrap();
    let kept: (String, Option<i64>) =
        sqlx::query_as("SELECT status, rule_id FROM rule_suggestions WHERE id = ?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(kept, ("accepted".to_owned(), Some(rule)));
    let made = crate::rules(&pool).await.unwrap().remove(0);
    assert_eq!((made.rule.id, made.enabled), (rule, true));
    assert_eq!(made.rule.actions, [Action::SetCategory(FOOD)]);

    // Nor does it come back, or make a second rule.
    correct(&pool, STATION, GAS, COFFEE).await;
    assert_eq!(open(&pool).await, []);
    assert!(matches!(
        accept(&pool, id, STATION, COFFEE).await,
        Err(RuleError::NotFound)
    ));
    assert_eq!(applied_state(&pool).await.1, ["auto", "always", "auto"]);
}

#[tokio::test]
async fn accepting_five_in_a_row_stops_always_reviewing_the_payee() {
    let (_dir, pool) = ledger().await;
    for _ in 0..PICKS_IN_A_ROW {
        review(&pool, CLUB, FOOD).await;
    }
    let id = rule_suggestions(&pool).await.unwrap()[0].id;
    accept(&pool, id, CLUB, FOOD).await.unwrap();
    assert_eq!(applied_state(&pool).await.1, ["auto", "auto", "auto"]);
    assert_eq!(open(&pool).await, []);
}

/// A row of the station kept as `category` in the history re-check.
async fn keep(pool: &SqlitePool, amount: i64, category: i64) -> i64 {
    let id = row(pool, STATION, amount, Some(category)).await;
    sqlx::query("INSERT INTO recheck_keeps (transaction_id) VALUES (?)")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
    id
}

async fn refresh_station(pool: &SqlitePool) {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    refresh_payee(&mut tx, STATION).await.unwrap();
    tx.commit().await.unwrap();
}

fn kept_under(from: i64, category: i64) -> (String, String, String) {
    (
        "recheck_keep".to_owned(),
        format!("[PayeeIs(1), AmountBetween(Money({from}), Money(-1))]"),
        format!("[SetCategory({category})]"),
    )
}

#[tokio::test]
async fn kept_rows_and_corrections_are_offered_together() {
    let (_dir, pool) = ledger().await;
    for amount in [-3000, -4000, -5000, -6000] {
        row(&pool, STATION, amount, Some(GAS)).await;
    }
    let coffee = keep(&pool, -300, COFFEE).await;
    keep(&pool, -400, COFFEE).await;
    // Corrected to Gas twice too: the whole payee, but for what was kept.
    for _ in 0..2 {
        let id = row(&pool, STATION, -7000, Some(FOOD)).await;
        pick(&pool, id, GAS).await;
    }
    let both = [
        kept_under(-1999, COFFEE),
        whole_payee("repeated_correction", STATION, GAS),
    ];
    assert_eq!(open(&pool).await, both);
    // Turned down, it doesn't come back, and the other stays.
    dismiss_first(&pool).await;
    refresh_station(&pool).await;
    assert_eq!(open(&pool).await, both[1..]);

    // It goes with the rows it came from.
    exec(&pool, "UPDATE rule_suggestions SET status = 'open'").await;
    pick(&pool, coffee, GAS).await;
    assert_eq!(open(&pool).await, both[1..]);
}

#[tokio::test]
async fn a_category_kept_and_corrected_to_is_offered_for_the_rows_like_the_kept_ones() {
    let (_dir, pool) = ledger().await;
    for amount in [-3000, -4000, -5000, -6000, -7000] {
        row(&pool, STATION, amount, Some(GAS)).await;
    }
    row(&pool, STATION, -8000, Some(FOOD)).await;
    keep(&pool, -300, COFFEE).await;
    keep(&pool, -400, COFFEE).await;
    correct(&pool, STATION, GAS, COFFEE).await;
    correct(&pool, STATION, GAS, COFFEE).await;
    assert_eq!(open(&pool).await, [kept_under(-1999, COFFEE)]);

    // Settled either way, the whole payee isn't offered in its place.
    let suggestion = rule_suggestions(&pool).await.unwrap().remove(0);
    let rule = NewRule {
        name: &Name::new("Fake rule").unwrap(),
        conditions: &suggestion.conditions,
        actions: &suggestion.actions,
    };
    accept_rule_suggestion(&pool, suggestion.id, rule, 1)
        .await
        .unwrap();
    refresh_station(&pool).await;
    assert_eq!(open(&pool).await, []);
    exec(
        &pool,
        "DELETE FROM rules; UPDATE rule_suggestions SET status = 'open'",
    )
    .await;
    dismiss_first(&pool).await;
    assert_eq!(open(&pool).await, []);
}

/// Waiting suggestions of Actual's: `payee` at that amount goes in `category`.
async fn from_actual_waiting(pool: &SqlitePool, payee: i64, category: i64) {
    sqlx::query(
        "INSERT INTO rule_suggestions (trigger, payee_id, conditions, actions)
         VALUES ('actual_import', ?1,
           json_array(json_object('field', 'payee_id', 'op', 'is', 'value', ?1),
                      json_object('field', 'amount_minor', 'op', 'is', 'value', -500)),
           json_array(json_object('set_category', ?2)))",
    )
    .bind(payee)
    .bind(category)
    .execute(pool)
    .await
    .unwrap();
}

fn imported(payee: i64, category: i64) -> (String, String, String) {
    (
        "actual_import".to_owned(),
        format!("[PayeeIs({payee}), AmountIs(Money(-500))]"),
        format!("[SetCategory({category})]"),
    )
}

#[tokio::test]
async fn actual_rules_wait_through_decisions_until_they_make_no_sense() {
    let (_dir, pool) = ledger().await;
    from_actual_waiting(&pool, STATION, COFFEE).await;
    from_actual_waiting(&pool, 3, COFFEE).await;
    from_actual_waiting(&pool, 3, FOOD).await;
    correct(&pool, STATION, COFFEE, GAS).await;
    let (coffee, food) = (imported(STATION, COFFEE), imported(STATION, FOOD));
    assert_eq!(
        open(&pool).await,
        [coffee.clone(), imported(3, COFFEE), imported(3, FOOD)]
    );
    // Merged, the two that say the same are one.
    merge_payees(&pool, 3, STATION).await.unwrap();
    assert_eq!(open(&pool).await, [coffee, food.clone()]);
    update_category(&pool, COFFEE, None, Some(true))
        .await
        .unwrap();
    assert_eq!(open(&pool).await, [food]);
    set_review_mode(&pool, STATION, ReviewMode::Always)
        .await
        .unwrap();
    assert_eq!(open(&pool).await, []);
}
