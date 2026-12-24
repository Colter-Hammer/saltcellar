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
use domain::history_vote::{self, Past, ReviewMode};
use sqlx::SqliteConnection;

use crate::{Error, SqlitePool, stamp};

/// One step after normalizing, which may decide the row.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// The payee's review setting: an always-review payee is never auto-categorized.
    ReviewSetting,
    /// The payee history vote.
    History,
}

/// The steps after transfer detection, in the spec's order. Rules (#118) go between the review
/// setting and the history vote, and the classifier (#125), which only suggests, last.
const STEPS: &[Step] = &[Step::ReviewSetting, Step::History];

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
}

/// `Break` decides the row. `Continue` passes it on, with the reason it waits for Review if no
/// later step decides.
type Flow = ControlFlow<Outcome, Option<String>>;

/// The new row as the steps see it.
struct NewRow {
    id: i64,
    payee_id: i64,
    mode: ReviewMode,
}

impl Step {
    async fn run(self, tx: &mut SqliteConnection, row: &NewRow) -> Result<Flow, Error> {
        match self {
            Step::ReviewSetting => Ok(review_setting(row)),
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
    for id in left {
        categorize_new_row(tx, id).await?;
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

/// The steps after transfer detection on row `id`, which has its payee. A row that already has a
/// category, split lines or a `categorized_by` is left as it is, so a person's choice is never
/// overwritten.
///
/// # Errors
/// If the database fails or holds a review mode the app can't read.
pub(crate) async fn categorize_new_row(tx: &mut SqliteConnection, id: i64) -> Result<(), Error> {
    let found = sqlx::query!(
        r#"SELECT p.id AS "payee_id!: i64", p.review_mode
           FROM transactions t JOIN payees p ON p.id = t.payee_id
           WHERE t.id = ? AND t.category_id IS NULL AND t.categorized_by IS NULL
             AND NOT EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)"#,
        id
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(found) = found else {
        return Ok(());
    };
    let mode = review_mode(&found.review_mode)?;
    let row = NewRow {
        id,
        payee_id: found.payee_id,
        mode,
    };
    let mut waits = None;
    for step in STEPS {
        match step.run(tx, &row).await? {
            ControlFlow::Break(outcome) => return decide(tx, row.id, outcome).await,
            ControlFlow::Continue(reason) => waits = reason.or(waits),
        }
    }
    match waits {
        Some(reason) => decide(tx, row.id, Outcome::Review { reason }).await,
        None => Ok(()),
    }
}

/// Step 7, Decide: an auto-applied category and its reason, or only the reason. `updated_at` and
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
    if row.mode != ReviewMode::Always {
        return ControlFlow::Continue(None);
    }
    // No history is needed for this reason.
    let reason = history_vote::decide::<i64>(row.mode, &[]).reason(|_| "");
    ControlFlow::Break(Outcome::Review { reason })
}

/// The payee history vote over every other row of the payee, as they are now. A payee with no
/// categorized row passes on. Hidden categories keep their votes but are never applied.
async fn history(tx: &mut SqliteConnection, row: &NewRow) -> Result<Flow, Error> {
    let past = past(tx, row.payee_id, row.id).await?;
    let decision = history_vote::decide(row.mode, &past);
    let mut categories = HashMap::new();
    for &id in decision.suggestions() {
        let category = sqlx::query!(
            r#"SELECT c.name, (c.hidden OR g.hidden) AS "hidden!: bool"
               FROM categories c JOIN category_groups g ON g.id = c.group_id
               WHERE c.id = ?"#,
            id
        )
        .fetch_one(&mut *tx)
        .await?;
        categories.insert(id, (category.name, category.hidden));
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
