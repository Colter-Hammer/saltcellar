//! **Apply to N past transactions?** (docs/spec/m3-categorization-review.md#4-rules): a rule, once
//! a person saved it, over the rows already here. It touches only uncategorized rows and ones the
//! app categorized, unless a person kept that category in the history re-check *(agent)*. What it would do is worked out first, by [`plan`], both to say how many and to
//! do it, so the two agree.

use std::ops::ControlFlow;

use domain::Money;
use domain::history_vote::ReviewMode;
use domain::rules::{Action, RuleSet};
use sqlx::SqliteConnection;

use super::{NewRow, Outcome, apply_rule, category, decide, history, review_mode};
use crate::{Error, SqlitePool};

/// A row the rule would change.
struct PastRow {
    row: NewRow,
    categorized: bool,
}

struct Plan {
    /// Every enabled rule, the one being applied among them.
    rules: RuleSet,
    /// Oldest first.
    rows: Vec<PastRow>,
}

/// How many past rows [`apply_rule_to_past`] would change with rule `id`; `None` if there's no
/// such rule.
///
/// # Errors
/// If the database fails or holds a value the app can't read.
pub async fn count_past_matches(pool: &SqlitePool, id: i64) -> Result<Option<u64>, Error> {
    let mut tx = pool.begin().await?;
    Ok(plan(&mut tx, id).await?.map(|plan| plan.rows.len() as u64))
}

/// Takes rule `id`'s actions on the past rows it applies to, as on new ones, except that a rule
/// which only renames or tags leaves the category a row has. Resolves to how many it changed;
/// `None` if there's no such rule. The other side a transfer takes isn't counted.
///
/// # Errors
/// If the database fails or holds a value the app can't read; nothing is written then.
pub async fn apply_rule_to_past(pool: &SqlitePool, id: i64) -> Result<Option<u64>, Error> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let Some(Plan { rules, rows }) = plan(&mut tx, id).await? else {
        return Ok(None);
    };
    let changed = rows.len() as u64;
    let mut transfers = false;
    for past in rows {
        transfers |= apply(&mut tx, past, &rules).await?;
    }
    // Only now, so that no row still to come is taken as another's other side.
    if transfers {
        crate::transfers::fill_missing_legs(&mut tx).await?;
    }
    tx.commit().await?;
    Ok(Some(changed))
}

/// The rows rule `id` applies to and would change; `None` if there's no such rule. None for a
/// disabled rule, or one whose category is hidden.
///
/// A row is the rule's when it's the first that matches, as for a new row. Left out: rows a person
/// or Actual's mapping categorized, split rows, transfer legs and candidates, rows Actual left
/// undecided or marked Transfer, always-review payees' rows, and rows the pipeline will still take.
async fn plan(tx: &mut SqliteConnection, id: i64) -> Result<Option<Plan>, Error> {
    let known = sqlx::query_scalar!("SELECT id FROM rules WHERE id = ?", id)
        .fetch_optional(&mut *tx)
        .await?;
    if known.is_none() {
        return Ok(None);
    }
    let rules = crate::rules::enabled(tx).await?;
    let mut rows = Vec::new();
    let Some(rule) = rules.rules().iter().find(|rule| rule.id == id) else {
        return Ok(Some(Plan { rules, rows }));
    };
    let mut tags = Vec::new();
    for action in &rule.actions {
        match *action {
            Action::SetCategory(id) if category(tx, id).await?.1 => {
                return Ok(Some(Plan { rules, rows }));
            }
            Action::AddTag(tag) => {
                tags.push(tag);
            }
            _ => {}
        }
    }
    let wanted_tags = serde_json::json!(tags).to_string();
    let found = sqlx::query!(
        r#"SELECT t.id AS "id!: i64", t.account_id, t.amount_minor, t.raw_description,
             t.bank_category, t.category_id, t.review_quiet AS "quiet!: bool",
             t.payee_edited AS "payee_edited!: bool", t.tags_edited AS "tags_edited!: bool",
             p.id AS "payee_id?: i64", p.review_mode AS "review_mode?",
             EXISTS (SELECT value FROM json_each(?)
                     EXCEPT SELECT tag_id FROM transaction_tags g WHERE g.transaction_id = t.id)
               AS "lacks_a_tag!: bool",
             EXISTS (SELECT 1 FROM rejected_transfers r
                     WHERE r.from_txn_id = t.id OR r.to_txn_id = t.id) AS "rejected!: bool"
           FROM transactions t
             JOIN v_possible_legs l ON l.id = t.id AND NOT l.marked_transfer
             LEFT JOIN payees p ON p.id = t.payee_id
           WHERE (t.categorized_by IN ('rule', 'history')
                  OR (t.categorized_by IS NULL AND t.category_id IS NULL))
             AND (t.category_id IS NULL
                  OR t.id NOT IN (SELECT transaction_id FROM recheck_keeps))
             AND t.needs_pipeline = 0 AND t.awaiting_transfer_until IS NULL
           ORDER BY t.date, t.id"#,
        wanted_tags
    )
    .fetch_all(&mut *tx)
    .await?;
    for past in found {
        let payee = match (past.payee_id, past.review_mode) {
            (Some(payee), Some(mode)) => Some((payee, review_mode(&mode)?)),
            _ => None,
        };
        if matches!(payee, Some((_, ReviewMode::Always))) {
            continue;
        }
        let row = NewRow {
            id: past.id,
            payee,
            account_id: past.account_id,
            amount: Money::from_minor(past.amount_minor),
            raw_description: past.raw_description,
            bank_category: past.bank_category,
            may_transfer: !past.rejected,
        };
        if rules.first_match(&row.facts()).map(|first| first.id) != Some(id) {
            continue;
        }
        let changes = rule.actions.iter().any(|action| match *action {
            Action::SetCategory(category) => past.category_id != Some(category),
            // Quiet rows are uncategorized but not in Review.
            Action::SendToReview => past.category_id.is_some() || past.quiet,
            Action::MarkTransferTo(_) => true,
            Action::RenamePayee(to) => !past.payee_edited && past.payee_id != Some(to),
            Action::AddTag(_) => !past.tags_edited && past.lacks_a_tag,
        });
        if changes {
            rows.push(PastRow {
                row,
                categorized: past.category_id.is_some(),
            });
        }
    }
    Ok(Some(Plan { rules, rows }))
}

/// Takes the rule's actions on one row. True if that made it one side of a transfer, whose other
/// side is still to be found.
async fn apply(
    tx: &mut SqliteConnection,
    PastRow {
        mut row,
        categorized,
    }: PastRow,
    rules: &RuleSet,
) -> Result<bool, Error> {
    let payee = row.payee.map(|(id, _)| id);
    match apply_rule(tx, &mut row, rules).await? {
        ControlFlow::Break(Outcome::Transfer { account_id, reason }) => {
            sqlx::query!(
                "UPDATE transactions
                 SET category_id = NULL, categorized_by = 'transfer', categorization_reason = ?,
                     review_quiet = 0
                 WHERE id = ?",
                reason,
                row.id
            )
            .execute(&mut *tx)
            .await?;
            crate::transfers::write_one_leg(tx, row.id, account_id, None).await?;
            return Ok(true);
        }
        ControlFlow::Break(Outcome::Review { reason }) => {
            // In Review however old it is: a person asked for it.
            sqlx::query!(
                "UPDATE transactions
                 SET category_id = NULL, categorized_by = NULL, categorization_reason = ?,
                     review_quiet = 0
                 WHERE id = ?",
                reason,
                row.id
            )
            .execute(&mut *tx)
            .await?;
        }
        ControlFlow::Break(outcome) => decide(tx, row.id, outcome).await?,
        // Only labels. An uncategorized row gets its new payee's history, as a new one would.
        ControlFlow::Continue(_) if !categorized && row.payee.map(|(id, _)| id) != payee => {
            match history(tx, &row).await? {
                ControlFlow::Break(outcome) => decide(tx, row.id, outcome).await?,
                ControlFlow::Continue(Some(reason)) => {
                    decide(tx, row.id, Outcome::Review { reason }).await?;
                }
                ControlFlow::Continue(None) => {}
            }
        }
        ControlFlow::Continue(_) => {}
    }
    Ok(false)
}

#[cfg(test)]
#[path = "apply_past_tests.rs"]
mod tests;
