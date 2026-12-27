//! The categorization pipeline for new rows from sync or file import, after their payees are set
//! (docs/spec/m3-categorization-review.md#the-pipeline): transfer detection over all of them, then
//! for each row it leaves the [`STEPS`] in order until one decides, and Decide (#7-decide) writes
//! the category or the reason it waits for Review.
//!
//! Inserting a row only marks it `needs_pipeline`; [`run`] takes every marked row, once a whole
//! sync or file is in. Whether a pair is strong depends on every other row near it, so pairing row
//! by row would depend on which account came first.
//!
//! Manual entry never comes here: a manual row is categorized by the person entering it.

use std::collections::HashMap;
use std::ops::ControlFlow;

use domain::Date;
use domain::Money;
use domain::history_vote::{self, Past, ReviewMode};
use domain::rules::{Action, Facts, RuleSet};
use sqlx::SqliteConnection;

use crate::{Error, SqlitePool, stamp};

mod apply_past;

pub use apply_past::{apply_rule_to_past, count_past_matches};

/// One step after normalizing, which may decide the row.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// The payee's review setting: an always-review payee is never auto-categorized.
    ReviewSetting,
    /// The first rule that matches.
    Rules,
    /// The payee history vote.
    History,
}

/// The steps after transfer detection, in the spec's order. The classifier (#125), which only
/// suggests, goes last.
const STEPS: &[Step] = &[Step::ReviewSetting, Step::Rules, Step::History];

/// What a step decided.
enum Outcome {
    /// Auto-apply the category; `by` is what `categorized_by` records.
    Apply {
        category_id: i64,
        by: &'static str,
        reason: String,
    },
    /// Leave it uncategorized, for Review.
    Review { reason: String },
    /// Make it one side of a transfer with this account.
    Transfer { account_id: i64, reason: String },
}

/// `Break` decides the row. `Continue` passes it on, with the reason it waits for Review if no
/// later step decides.
type Flow = ControlFlow<Outcome, Option<String>>;

/// The new row as the steps see it.
struct NewRow {
    id: i64,
    /// Its payee and that one's review setting; a rule may change both.
    payee: Option<(i64, ReviewMode)>,
    account_id: i64,
    amount: Money,
    raw_description: String,
    bank_category: Option<String>,
    /// False once a person said it isn't a transfer.
    may_transfer: bool,
}

impl NewRow {
    /// What rules can look at.
    fn facts(&self) -> Facts<'_> {
        Facts {
            payee: self.payee.map(|(id, _)| id),
            account: self.account_id,
            amount: self.amount,
            raw_description: &self.raw_description,
            bank_category: self.bank_category.as_deref(),
            may_transfer: self.may_transfer,
        }
    }
}

impl Step {
    async fn run(
        self,
        tx: &mut SqliteConnection,
        row: &mut NewRow,
        rules: &RuleSet,
    ) -> Result<Flow, Error> {
        match self {
            Step::ReviewSetting => Ok(review_setting(row)),
            Step::Rules => apply_rule(tx, row, rules).await,
            Step::History => history(tx, row).await,
        }
    }
}

/// The reason on a row with no payee to have a history *(agent)*.
const NO_PAYEE: &str = "no payee";

/// Runs the pipeline over the rows waiting for it at `now`, in one transaction. Resolves to how
/// many it took.
///
/// # Errors
/// If the database fails or holds a value the app can't read; nothing is written then.
pub async fn run_pipeline(pool: &SqlitePool, now: jiff::Timestamp) -> Result<u64, Error> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let today = today(&mut tx, now).await?;
    let ran = run(&mut tx, today).await?;
    tx.commit().await?;
    Ok(ran)
}

/// Whether [`run_pipeline`] has anything to do at `now`: a row an interrupted sync left, or a lone
/// transfer leg whose wait is over.
///
/// # Errors
/// If the database fails or holds a timezone the app can't read.
pub async fn pipeline_due(pool: &SqlitePool, now: jiff::Timestamp) -> Result<bool, Error> {
    let mut conn = pool.acquire().await?;
    let today = today(&mut conn, now).await?.to_string();
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM transactions WHERE needs_pipeline = 1)
             OR EXISTS (SELECT 1 FROM transactions
                        WHERE awaiting_transfer_until < ? AND awaiting_transfer_until IS NOT NULL
                          AND category_id IS NULL AND categorized_by IS NULL) AS "due!: bool""#,
        today
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// The day `now` is in the household's timezone; in UTC before setup.
pub(crate) async fn today(tx: &mut SqliteConnection, now: jiff::Timestamp) -> Result<Date, Error> {
    let zone = sqlx::query_scalar!("SELECT timezone FROM household WHERE id = 1")
        .fetch_optional(tx)
        .await?
        .unwrap_or_else(|| "UTC".to_owned());
    let unreadable = |what, value| Error::Unreadable { what, value };
    let day = now
        .in_tz(&zone)
        .map_err(|_| unreadable("a timezone", zone))?
        .date();
    Date::from_ymd(day.year(), day.month(), day.day()).map_err(|_| unreadable("a day", stamp(now)))
}

/// Runs the pipeline over every row marked `needs_pipeline`, and every lone transfer leg whose
/// wait ended before `today`, oldest first. A row that has a category, split lines or a
/// `categorized_by`, or that waits under **Decide later**, is only unmarked, so a person's choice
/// is never overwritten. Resolves to how many rows went through.
///
/// # Errors
/// If the database fails or holds a value the app can't read.
pub(crate) async fn run(tx: &mut SqliteConnection, today: Date) -> Result<u64, Error> {
    run_without(tx, today, &[]).await
}

/// [`run`], with the rows `not_legs` left out of transfer detection: a person just said they aren't
/// legs.
///
/// # Errors
/// As [`run`].
pub(crate) async fn run_without(
    tx: &mut SqliteConnection,
    today: Date,
    not_legs: &[i64],
) -> Result<u64, Error> {
    let day = today.to_string();
    // Their wait over, these go straight on: a partner would have found them when it came.
    let expired = sqlx::query_scalar!(
        r#"UPDATE transactions SET awaiting_transfer_until = NULL, categorization_reason = NULL
           WHERE awaiting_transfer_until < ? AND awaiting_transfer_until IS NOT NULL
             AND category_id IS NULL AND categorized_by IS NULL AND needs_pipeline = 0
           RETURNING id AS "id!: i64""#,
        day
    )
    .fetch_all(&mut *tx)
    .await?;
    crate::transfers::fill_missing_legs(tx).await?;
    let fresh = sqlx::query_scalar!(
        r#"SELECT t.id AS "id!: i64"
           FROM transactions t JOIN v_possible_legs l ON l.id = t.id
           WHERE t.needs_pipeline = 1 AND t.category_id IS NULL AND t.categorized_by IS NULL
           ORDER BY t.date, t.id"#
    )
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE transactions
         SET categorization_reason = CASE WHEN id IN (SELECT id FROM v_possible_legs)
               AND category_id IS NULL AND categorized_by IS NULL
               THEN NULL ELSE categorization_reason END,
             awaiting_transfer_until = NULL, needs_pipeline = 0
         WHERE needs_pipeline = 1"
    )
    .execute(&mut *tx)
    .await?;
    let mut left = if fresh.is_empty() {
        Vec::new()
    } else {
        crate::transfers::find(tx, &fresh, today, not_legs).await?
    };
    // One a new row just paired with is settled, and one under Decide later isn't the app's.
    for &id in &expired {
        let open = sqlx::query_scalar!("SELECT id FROM v_possible_legs WHERE id = ?", id)
            .fetch_optional(&mut *tx)
            .await?;
        if open.is_some() {
            left.push(id);
        }
    }
    if left.is_empty() {
        return Ok((expired.len() + fresh.len()) as u64);
    }
    let rules = crate::rules::enabled(tx).await?;
    for id in left {
        categorize_new_row(tx, id, &rules, !not_legs.contains(&id)).await?;
        sqlx::query!(
            "UPDATE transactions SET categorization_reason = ?
             WHERE id = ? AND category_id IS NULL AND categorization_reason IS NULL",
            NO_PAYEE,
            id
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok((expired.len() + fresh.len()) as u64)
}

/// The steps after transfer detection on row `id`, which has its payee if it gets one, with the
/// enabled `rules`. Only when `may_transfer` can one make it a transfer. A row that already has a
/// category, split lines or a `categorized_by` is left as it is, so a person's choice is never
/// overwritten.
///
/// # Errors
/// If the database fails or holds a review mode the app can't read.
async fn categorize_new_row(
    tx: &mut SqliteConnection,
    id: i64,
    rules: &RuleSet,
    may_transfer: bool,
) -> Result<(), Error> {
    let found = sqlx::query!(
        r#"SELECT p.id AS "payee_id?: i64", p.review_mode AS "review_mode?", t.account_id,
             t.amount_minor, t.raw_description, t.bank_category
           FROM transactions t LEFT JOIN payees p ON p.id = t.payee_id
           WHERE t.id = ? AND t.category_id IS NULL AND t.categorized_by IS NULL
             AND NOT EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)"#,
        id
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(found) = found else {
        return Ok(());
    };
    let payee = match (found.payee_id, found.review_mode) {
        (Some(payee), Some(mode)) => Some((payee, review_mode(&mode)?)),
        _ => None,
    };
    let mut row = NewRow {
        id,
        payee,
        account_id: found.account_id,
        amount: Money::from_minor(found.amount_minor),
        raw_description: found.raw_description,
        bank_category: found.bank_category,
        may_transfer,
    };
    let mut waits = None;
    for step in STEPS {
        match step.run(tx, &mut row, rules).await? {
            ControlFlow::Break(outcome) => return decide(tx, row.id, outcome).await,
            ControlFlow::Continue(reason) => waits = reason.or(waits),
        }
    }
    match waits {
        Some(reason) => decide(tx, row.id, Outcome::Review { reason }).await,
        None => Ok(()),
    }
}

/// Step 7, Decide: an auto-applied category or transfer and its reason, or only the reason. `updated_at` and
/// `updated_by` stay, so the row doesn't count as edited.
async fn decide(tx: &mut SqliteConnection, id: i64, outcome: Outcome) -> Result<(), Error> {
    match outcome {
        Outcome::Apply {
            category_id,
            by,
            reason,
        } => {
            // A categorized row isn't an "Imported, uncategorized" one, however old.
            sqlx::query!(
                "UPDATE transactions
                 SET category_id = ?, categorized_by = ?, categorization_reason = ?,
                     review_quiet = 0
                 WHERE id = ?",
                category_id,
                by,
                reason,
                id
            )
            .execute(tx)
            .await?;
        }
        Outcome::Transfer { account_id, reason } => {
            sqlx::query!(
                "UPDATE transactions
                 SET categorized_by = 'transfer', categorization_reason = ?, review_quiet = 0
                 WHERE id = ?",
                reason,
                id
            )
            .execute(&mut *tx)
            .await?;
            crate::transfers::write_one_leg(tx, id, account_id, None).await?;
            // At once: a row later in this run may be its other side, with a transfer rule too.
            crate::transfers::fill_missing_legs(tx).await?;
        }
        Outcome::Review { reason } => {
            sqlx::query!(
                "UPDATE transactions SET categorization_reason = ? WHERE id = ?",
                reason,
                id
            )
            .execute(tx)
            .await?;
        }
    }
    Ok(())
}

/// Sends an always-review payee's row to Review.
fn review_setting(row: &NewRow) -> Flow {
    match row.payee {
        Some((_, mode @ ReviewMode::Always)) => {
            // No history is needed for this reason.
            let reason = history_vote::decide::<i64>(mode, &[]).reason(|_| "");
            ControlFlow::Break(Outcome::Review { reason })
        }
        _ => ControlFlow::Continue(None),
    }
}

/// Takes the actions of the first rule that matches the row. One that only renames the payee or
/// adds tags passes it on, under its new payee. A payee or tags a person set stay.
async fn apply_rule(
    tx: &mut SqliteConnection,
    row: &mut NewRow,
    rules: &RuleSet,
) -> Result<Flow, Error> {
    let Some(rule) = rules.first_match(&row.facts()) else {
        return Ok(ControlFlow::Continue(None));
    };
    let reason = format!("rule: {}", rule.name);
    let mut outcome = None;
    for action in &rule.actions {
        match *action {
            Action::SetCategory(category_id) => {
                let (name, hidden) = category(tx, category_id).await?;
                outcome = Some(if hidden {
                    let reason = format!("{reason}, but its category is hidden: {name}");
                    Outcome::Review { reason }
                } else {
                    Outcome::Apply {
                        category_id,
                        by: "rule",
                        reason: reason.clone(),
                    }
                });
            }
            Action::SendToReview => {
                outcome = Some(Outcome::Review {
                    reason: reason.clone(),
                });
            }
            Action::MarkTransferTo(account_id) => {
                outcome = Some(Outcome::Transfer {
                    account_id,
                    reason: reason.clone(),
                });
            }
            Action::RenamePayee(payee_id) => rename_payee(tx, row, payee_id).await?,
            Action::AddTag(tag_id) => {
                sqlx::query!(
                    "INSERT OR IGNORE INTO transaction_tags (transaction_id, tag_id)
                     SELECT id, ? FROM transactions WHERE id = ? AND NOT tags_edited",
                    tag_id,
                    row.id
                )
                .execute(&mut *tx)
                .await?;
            }
        }
    }
    // The payee it has now may be an always-review one, which no rule categorizes.
    if !matches!(
        outcome,
        Some(Outcome::Transfer { .. } | Outcome::Review { .. })
    ) && let ControlFlow::Break(review) = review_setting(row)
    {
        return Ok(ControlFlow::Break(review));
    }
    Ok(match outcome {
        Some(outcome) => ControlFlow::Break(outcome),
        None => ControlFlow::Continue(None),
    })
}

/// Repoints the row to payee `payee_id`, unless a person chose the one it has.
async fn rename_payee(
    tx: &mut SqliteConnection,
    row: &mut NewRow,
    payee_id: i64,
) -> Result<(), Error> {
    let renamed = sqlx::query!(
        "UPDATE transactions SET payee_id = ? WHERE id = ? AND NOT payee_edited",
        payee_id,
        row.id
    )
    .execute(&mut *tx)
    .await?;
    if renamed.rows_affected() > 0 {
        let mode = sqlx::query_scalar!("SELECT review_mode FROM payees WHERE id = ?", payee_id)
            .fetch_one(&mut *tx)
            .await?;
        row.payee = Some((payee_id, review_mode(&mode)?));
    }
    Ok(())
}

/// Category `id`'s name, and whether it or its group is hidden.
async fn category(tx: &mut SqliteConnection, id: i64) -> Result<(String, bool), sqlx::Error> {
    let found = sqlx::query!(
        r#"SELECT c.name, (c.hidden OR g.hidden) AS "hidden!: bool"
           FROM categories c JOIN category_groups g ON g.id = c.group_id
           WHERE c.id = ?"#,
        id
    )
    .fetch_one(tx)
    .await?;
    Ok((found.name, found.hidden))
}

/// The payee history vote over every other row of the payee, as they are now. A payee with no
/// categorized row passes on. Hidden categories keep their votes but are never applied.
async fn history(tx: &mut SqliteConnection, row: &NewRow) -> Result<Flow, Error> {
    let Some((payee_id, mode)) = row.payee else {
        return Ok(ControlFlow::Continue(None));
    };
    let past = past(tx, payee_id, row.id).await?;
    let decision = history_vote::decide(mode, &past);
    let mut categories = HashMap::new();
    for &id in decision.suggestions() {
        categories.insert(id, category(tx, id).await?);
    }
    let reason = decision.reason(|id| categories.get(id).map_or("", |(name, _)| name.as_str()));
    Ok(match decision {
        history_vote::Decision::Apply { category, .. } => {
            ControlFlow::Break(match categories.get(&category) {
                Some((name, true)) => Outcome::Review {
                    reason: format!("usual category is hidden: {name}"),
                },
                _ => Outcome::Apply {
                    category_id: category,
                    by: "history",
                    reason,
                },
            })
        }
        // No usable history: a later step may still have something to say.
        history_vote::Decision::Review { .. } if categories.is_empty() => {
            ControlFlow::Continue(Some(reason))
        }
        history_vote::Decision::Review { .. } => ControlFlow::Break(Outcome::Review { reason }),
    })
}

/// Every row of payee `payee_id` but `except`, as it is now, oldest first.
pub(crate) async fn past(
    tx: &mut SqliteConnection,
    payee_id: i64,
    except: i64,
) -> Result<Vec<Past<i64>>, Error> {
    Ok(sqlx::query!(
        r#"SELECT category_id, categorized_by,
             EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)
               AS "split!: bool"
           FROM transactions t WHERE payee_id = ? AND id <> ?
           ORDER BY date, id"#,
        payee_id,
        except
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|past| match past.category_id {
        _ if past.split => Past::Split,
        Some(category) => Past::Categorized {
            category,
            by_user: past.categorized_by.as_deref() == Some("user"),
        },
        None => Past::Uncategorized,
    })
    .collect())
}

/// A payee's stored review setting.
pub(crate) fn review_mode(stored: &str) -> Result<ReviewMode, Error> {
    stored.parse().map_err(|_| Error::Unreadable {
        what: "a review mode",
        value: stored.to_owned(),
    })
}

#[cfg(test)]
#[path = "pipeline_tests.rs"]
mod tests;
