//! Rules the app proposes (docs/spec/m3-categorization-review.md#rule-suggestions): kept in
//! `rule_suggestions` until a person accepts or dismisses them, and never applied from there. When
//! to propose one is `domain::rule_suggestions`'.
//!
//! A payee's open suggestions are worked out again whenever a person decides one of its
//! transactions, so one that no longer holds goes, and an undone pick takes its suggestion with it.
//! The ones made of Actual's rules come with an import instead, and go with it when it's undone.

use domain::Money;
use domain::history_vote::ReviewMode;
use domain::import::SuggestedRule;
use domain::rule_suggestions::{Evidence, PICKS_IN_A_ROW, Proposal, Row, Trigger, propose};
use domain::rules::{Action, Condition};
use sqlx::SqliteConnection;

use crate::rules::{actions_json, conditions_json, read_actions, read_conditions};
use crate::{Error, NewRule, RuleError, SqlitePool};

/// A proposed rule waiting for a person.
#[derive(Debug, Clone)]
pub struct RuleSuggestion {
    pub id: i64,
    /// As stored (docs/spec/schema.sql).
    pub trigger: String,
    pub payee_id: Option<i64>,
    pub conditions: Vec<Condition>,
    pub actions: Vec<Action>,
}

impl RuleSuggestion {
    /// Whether accepting it also stops always reviewing its payee.
    #[must_use]
    pub fn drops_always_review(&self) -> bool {
        stops_always_review(&self.trigger)
    }
}

/// The suggestions waiting for a person, oldest first.
///
/// # Errors
/// If the database fails or holds a rule the app can't read.
pub async fn rule_suggestions(pool: &SqlitePool) -> Result<Vec<RuleSuggestion>, Error> {
    sqlx::query!(
        r#"SELECT id AS "id!: i64", trigger, payee_id, conditions, actions
           FROM rule_suggestions WHERE status = 'open' ORDER BY id"#
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|row| {
        Ok(RuleSuggestion {
            id: row.id,
            trigger: row.trigger,
            payee_id: row.payee_id,
            conditions: read_conditions(&row.conditions)?,
            actions: read_actions(&row.actions)?,
        })
    })
    .collect()
}

/// Makes `rule` out of suggestion `id`, which may have been edited since, by login `user_id`. A
/// suggestion to stop always reviewing its payee sets that payee back to auto. Resolves to the
/// rule's id.
///
/// # Errors
/// [`RuleError::NotFound`] if the suggestion isn't waiting, or as [`crate::create_rule`]; nothing
/// changes then.
pub async fn accept_rule_suggestion(
    pool: &SqlitePool,
    id: i64,
    rule: NewRule<'_>,
    user_id: i64,
) -> Result<i64, RuleError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let suggestion = sqlx::query!(
        "UPDATE rule_suggestions SET status = 'accepted' WHERE id = ? AND status = 'open'
         RETURNING trigger, payee_id",
        id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(RuleError::NotFound)?;
    let rule_id = crate::rules::insert(&mut tx, rule, user_id).await?;
    sqlx::query!(
        "UPDATE rule_suggestions SET rule_id = ? WHERE id = ?",
        rule_id,
        id
    )
    .execute(&mut *tx)
    .await?;
    if let Some(payee) = suggestion.payee_id
        && stops_always_review(&suggestion.trigger)
    {
        crate::payees::change_review_mode(&mut tx, payee, ReviewMode::Auto).await?;
    }
    tx.commit().await?;
    Ok(rule_id)
}

fn stops_always_review(trigger: &str) -> bool {
    trigger == Trigger::ConsistentReviewPick.as_str()
}

/// Turns suggestion `id` down: the same trigger doesn't propose that category for the payee again.
/// False if it isn't waiting.
///
/// # Errors
/// If the database fails or holds a rule the app can't read.
pub async fn dismiss_rule_suggestion(pool: &SqlitePool, id: i64) -> Result<bool, Error> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let Some(payee) = sqlx::query_scalar!(
        "UPDATE rule_suggestions SET status = 'dismissed' WHERE id = ? AND status = 'open'
         RETURNING payee_id",
        id
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(false);
    };
    // The rest of an amount split goes with its smaller side; another category corrected to twice
    // takes the dismissed one's place.
    if let Some(payee) = payee {
        refresh_payee(&mut tx, payee).await?;
    }
    tx.commit().await?;
    Ok(true)
}

/// Works out the suggestions for row `id`'s payee again, after a person decided the row.
///
/// # Errors
/// If the database fails or holds a value the app can't read.
pub(crate) async fn refresh(tx: &mut SqliteConnection, id: i64) -> Result<(), Error> {
    let payee = sqlx::query_scalar!("SELECT payee_id FROM transactions WHERE id = ?", id)
        .fetch_optional(&mut *tx)
        .await?
        .flatten();
    match payee {
        Some(payee) => refresh_payee(tx, payee).await,
        None => Ok(()),
    }
}

/// Works out the suggestions again for every payee that has one open, after transactions went or
/// changed payee, or a category was hidden: one that no longer holds goes.
///
/// # Errors
/// If the database fails or holds a value the app can't read.
pub(crate) async fn recheck(tx: &mut SqliteConnection) -> Result<(), Error> {
    let payees = sqlx::query_scalar!(
        r#"SELECT DISTINCT payee_id AS "payee!: i64" FROM rule_suggestions
           WHERE status = 'open' AND payee_id IS NOT NULL"#
    )
    .fetch_all(&mut *tx)
    .await?;
    for payee in payees {
        refresh_payee(tx, payee).await?;
    }
    Ok(())
}

/// Makes payee `payee`'s open suggestions the ones that hold now. One that was accepted or
/// dismissed, or that the household has a rule for, isn't opened again.
///
/// # Errors
/// If the database fails or holds a value the app can't read.
pub(crate) async fn refresh_payee(tx: &mut SqliteConnection, payee: i64) -> Result<(), Error> {
    let mode = sqlx::query_scalar!("SELECT review_mode FROM payees WHERE id = ?", payee)
        .fetch_one(&mut *tx)
        .await?;
    let mode = crate::pipeline::review_mode(&mode)?;
    drop_imported(tx, payee).await?;
    let mut holding = Vec::new();
    let mut kept = Vec::new();
    for proposal in evidence_for(tx, payee, mode).await? {
        let actions = actions_json(&[Action::SetCategory(proposal.category)]);
        let trigger = proposal.trigger.as_str();
        // Both halves of an amount split are offered, the second only as the first's "otherwise".
        // So is each category kept rows set apart. Of repeated corrections' categories, one: the
        // first not turned down, but never one that kept rows set apart, whatever became of that
        // suggestion: the whole payee would take the others with it.
        let split = proposal.trigger == Trigger::AmountPattern;
        let keep = proposal.trigger == Trigger::RecheckKeep;
        if kept.contains(&proposal.category) {
            continue;
        }
        if keep {
            kept.push(proposal.category);
        }
        let dismissed = has(tx, payee, trigger, &actions, "dismissed").await?;
        if dismissed || !offered(tx, proposal.category).await? {
            if split {
                break;
            }
            continue;
        }
        // An always-review payee's rule does nothing until it stops being one, so having the rule
        // doesn't settle that suggestion.
        let settled = has(tx, payee, trigger, &actions, "accepted").await?
            || (proposal.trigger != Trigger::ConsistentReviewPick
                && has_rule(tx, &proposal).await?);
        if settled {
            if split || keep {
                continue;
            }
            break;
        }
        let conditions = conditions_json(&proposal.conditions);
        // The same one keeps its id when only the boundary moved.
        let open = sqlx::query_scalar!(
            r#"UPDATE rule_suggestions SET conditions = ?1
               WHERE id = (SELECT min(id) FROM rule_suggestions
                           WHERE payee_id = ?2 AND trigger = ?3 AND actions = ?4
                             AND status = 'open')
               RETURNING id AS "id!: i64""#,
            conditions,
            payee,
            trigger,
            actions
        )
        .fetch_optional(&mut *tx)
        .await?;
        holding.push(match open {
            Some(id) => id,
            None => {
                sqlx::query_scalar!(
                    r#"INSERT INTO rule_suggestions (trigger, payee_id, conditions, actions)
                       VALUES (?, ?, ?, ?) RETURNING id AS "id!: i64""#,
                    trigger,
                    payee,
                    conditions,
                    actions
                )
                .fetch_one(&mut *tx)
                .await?
            }
        });
        if !split && !keep {
            break;
        }
    }
    let holding = serde_json::Value::from(holding).to_string();
    sqlx::query!(
        "DELETE FROM rule_suggestions
         WHERE payee_id = ? AND status = 'open'
           AND trigger IN ('repeated_correction', 'amount_pattern', 'consistent_review_pick',
                           'recheck_keep')
           AND id NOT IN (SELECT value FROM json_each(?))",
        payee,
        holding
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// Suggests Actual's `rules`, which import `batch_id` brought. Left out: one for a payee the app
/// doesn't have, since none of its rows came in, or that's always reviewed, which no rule reaches;
/// one for a hidden category; and one that was suggested before, whatever became of it, or that the
/// household has as a rule. Resolves to how many were suggested.
///
/// # Errors
/// If the database fails or holds a rule the app can't read.
pub(crate) async fn from_actual(
    tx: &mut SqliteConnection,
    batch_id: i64,
    rules: &[SuggestedRule],
) -> Result<u64, Error> {
    let household = crate::rules::all(tx).await?;
    let mut suggested = 0;
    for rule in rules {
        let Some(payee) = crate::payees::payee_by_name(tx, &rule.payee).await? else {
            continue;
        };
        let conditions = conditions_json(&[Condition::PayeeIs(payee), rule.amount.condition()]);
        let other_way = conditions_json(&[rule.amount.condition(), Condition::PayeeIs(payee)]);
        let actions = actions_json(&[Action::SetCategory(rule.category_id)]);
        let has_it = household.iter().any(|own| {
            let own_conditions = conditions_json(&own.conditions);
            actions_json(&own.actions) == actions
                && (own_conditions == conditions || own_conditions == other_way)
        });
        if has_it || !offered(tx, rule.category_id).await? {
            continue;
        }
        suggested += sqlx::query!(
            "INSERT INTO rule_suggestions (trigger, payee_id, conditions, actions, batch_id)
             SELECT 'actual_import', id, ?2, ?3, ?4 FROM payees
             WHERE id = ?1 AND review_mode <> 'always'
               AND NOT EXISTS (SELECT 1 FROM rule_suggestions
                               WHERE trigger = 'actual_import' AND payee_id = ?1
                                 AND conditions = ?2 AND actions = ?3)",
            payee,
            conditions,
            actions,
            batch_id
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
    }
    Ok(suggested)
}

/// Import `batch_id` was undone: the suggestions it brought go, unless a person settled them.
///
/// # Errors
/// If the database fails.
pub(crate) async fn import_undone(
    tx: &mut SqliteConnection,
    batch_id: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "DELETE FROM rule_suggestions WHERE batch_id = ? AND status = 'open'",
        batch_id
    )
    .execute(tx)
    .await?;
    Ok(())
}

/// Drops payee `payee`'s open suggestions from Actual that make no sense anymore: it's always
/// reviewed, the category was hidden, or merging payees left it with the same one twice.
async fn drop_imported(tx: &mut SqliteConnection, payee: i64) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "DELETE FROM rule_suggestions AS s
         WHERE payee_id = ?1 AND status = 'open' AND trigger = 'actual_import'
           AND ((SELECT review_mode FROM payees WHERE id = ?1) = 'always'
                OR (SELECT c.hidden OR g.hidden FROM categories c
                    JOIN category_groups g ON g.id = c.group_id
                    WHERE c.id = s.actions ->> '$[0].set_category')
                OR EXISTS (SELECT 1 FROM rule_suggestions o
                           WHERE o.payee_id = ?1 AND o.trigger = 'actual_import'
                             AND o.conditions = s.conditions AND o.actions = s.actions
                             AND (o.status <> 'open' OR o.id < s.id)))",
        payee
    )
    .execute(tx)
    .await?;
    Ok(())
}

/// Payee `payee`'s review setting was saved: its suggestions that the setting makes pointless go.
/// Setting it to always review never proposes to stop at once.
///
/// # Errors
/// If the database fails.
pub(crate) async fn mode_changed(tx: &mut SqliteConnection, payee: i64) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "DELETE FROM rule_suggestions
         WHERE payee_id = ?1 AND status = 'open'
           AND CASE (SELECT review_mode FROM payees WHERE id = ?1)
                 WHEN 'always' THEN trigger <> 'consistent_review_pick'
                 ELSE trigger = 'consistent_review_pick' END",
        payee
    )
    .execute(tx)
    .await?;
    Ok(())
}

/// What to propose for payee `payee` from its transactions as they are now.
async fn evidence_for(
    tx: &mut SqliteConnection,
    payee: i64,
    mode: ReviewMode,
) -> Result<Vec<Proposal>, Error> {
    // A pick in Review corrects the app when it isn't the first suggestion from history. The
    // classifier's are guesses about a payee with none.
    let corrections = sqlx::query_scalar!(
        r#"SELECT f.final_category_id AS "category!: i64"
           FROM categorization_feedback f
           JOIN transactions t ON t.id = f.transaction_id AND t.category_id = f.final_category_id
           WHERE t.payee_id = ?
             AND (f.previous_category_id IS NOT NULL
                  OR (f.top_suggestion_id <> f.final_category_id AND f.top_suggestion_by = 'history'))
           GROUP BY f.transaction_id
           ORDER BY max(f.id)"#,
        payee
    )
    .fetch_all(&mut *tx)
    .await?;
    let in_a_row = i64::try_from(PICKS_IN_A_ROW).unwrap_or(i64::MAX);
    let picks = sqlx::query_scalar!(
        "SELECT t.category_id FROM transactions t
         JOIN categorization_feedback f ON f.transaction_id = t.id
         WHERE t.payee_id = ?
         GROUP BY t.id
         ORDER BY max(f.id) DESC LIMIT ?",
        payee,
        in_a_row
    )
    .fetch_all(&mut *tx)
    .await?;
    let rows: Vec<Row> = sqlx::query!(
        r#"SELECT amount_minor, category_id, account_id, bank_category,
             EXISTS (SELECT 1 FROM recheck_keeps k WHERE k.transaction_id = t.id) AS "kept!: bool"
         FROM transactions t
         WHERE payee_id = ?
           AND (category_id IS NOT NULL
                OR EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id))
         ORDER BY id"#,
        payee
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|row| Row {
        amount: Money::from_minor(row.amount_minor),
        category: row.category_id,
        kept: row.kept,
        account: row.account_id,
        bank_category: row.bank_category,
    })
    .collect();
    Ok(propose(&Evidence {
        payee,
        mode,
        corrections: &corrections,
        picks: &picks,
        rows: &rows,
    }))
}

/// Whether the payee has a suggestion from the trigger, with those actions, in that status.
async fn has(
    tx: &mut SqliteConnection,
    payee: i64,
    trigger: &str,
    actions: &str,
    status: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM rule_suggestions
             WHERE payee_id = ? AND trigger = ? AND actions = ? AND status = ?) AS "has!: bool""#,
        payee,
        trigger,
        actions,
        status
    )
    .fetch_one(tx)
    .await
}

/// Whether a rule may put rows in the category: a hidden one is never applied.
async fn offered(tx: &mut SqliteConnection, category: i64) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM categories c JOIN category_groups g ON g.id = c.group_id
             WHERE c.id = ? AND NOT c.hidden AND NOT g.hidden) AS "offered!: bool""#,
        category
    )
    .fetch_one(tx)
    .await
}

/// Whether the household has a rule like the proposal, on or off: the same category for the same
/// payee, on the same kinds of condition.
async fn has_rule(tx: &mut SqliteConnection, proposal: &Proposal) -> Result<bool, Error> {
    let kinds = proposal.conditions.iter().map(std::mem::discriminant);
    let kinds: Vec<_> = kinds.collect();
    let payee = proposal.conditions.iter().find_map(payee_of);
    Ok(crate::rules::all(tx).await?.iter().any(|rule| {
        rule.actions
            .contains(&Action::SetCategory(proposal.category))
            && rule.conditions.iter().find_map(payee_of) == payee
            && rule.conditions.len() == kinds.len()
            && rule
                .conditions
                .iter()
                .all(|condition| kinds.contains(&std::mem::discriminant(condition)))
    }))
}

fn payee_of(condition: &Condition) -> Option<i64> {
    match condition {
        Condition::PayeeIs(payee) => Some(*payee),
        _ => None,
    }
}

/// Payee `from` is being merged into `into`: its suggestions become the other's, dismissed ones
/// included. Its transactions and rules have moved already.
///
/// # Errors
/// If the database fails or holds a rule the app can't read.
pub(crate) async fn repoint_payee(
    tx: &mut SqliteConnection,
    from: i64,
    into: i64,
) -> Result<(), Error> {
    let moving = sqlx::query!(
        r#"SELECT id AS "id!: i64", conditions, actions FROM rule_suggestions WHERE payee_id = ?"#,
        from
    )
    .fetch_all(&mut *tx)
    .await?;
    for suggestion in moving {
        let mut conditions = read_conditions(&suggestion.conditions)?;
        let mut actions = read_actions(&suggestion.actions)?;
        crate::rules::rename(&mut conditions, &mut actions, from, into);
        let conditions = conditions_json(&conditions);
        let actions = actions_json(&actions);
        sqlx::query!(
            "UPDATE rule_suggestions SET payee_id = ?, conditions = ?, actions = ? WHERE id = ?",
            into,
            conditions,
            actions,
            suggestion.id
        )
        .execute(&mut *tx)
        .await?;
    }
    refresh_payee(tx, into).await
}

#[cfg(test)]
#[path = "rule_suggestions_tests.rs"]
mod tests;
