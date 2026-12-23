//! The categorization pipeline for a new row from sync or file import, after its payee is set
//! (docs/spec/m3-categorization-review.md#the-pipeline): the [`STEPS`] in order until one
//! decides, then Decide (#7-decide) writes the category or the reason it waits for Review.
//!
//! Manual entry never comes here: a manual row is categorized by the person entering it.

use std::collections::HashMap;

use domain::history_vote::{self, Past, ReviewMode};
use sqlx::SqliteConnection;

use crate::Error;

/// One step after normalizing, which may decide the row.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// The payee history vote, with the payee's review setting folded in.
    History,
}

/// The steps in the spec's order. Transfer detection (#114) goes before these, rules (#118)
/// before the history vote, and the classifier (#125), which only suggests, after it.
const STEPS: &[Step] = &[Step::History];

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

/// The new row as the steps see it.
struct NewRow {
    id: i64,
    payee_id: i64,
}

impl Step {
    /// The step's decision, or `None` to pass the row on.
    async fn run(self, tx: &mut SqliteConnection, row: &NewRow) -> Result<Option<Outcome>, Error> {
        match self {
            Step::History => history(tx, row).await.map(Some),
        }
    }
}

/// Runs the pipeline on row `id`, just inserted with its payee. A row that already has a
/// category, split lines or a `categorized_by` is left as it is, so a person's choice is never
/// overwritten.
///
/// # Errors
/// If the database fails or holds a review mode the app can't read.
pub(crate) async fn categorize_new_row(tx: &mut SqliteConnection, id: i64) -> Result<(), Error> {
    let payee_id = sqlx::query_scalar!(
        r#"SELECT payee_id AS "payee_id!: i64" FROM transactions t
           WHERE t.id = ? AND t.payee_id IS NOT NULL
             AND t.category_id IS NULL AND t.categorized_by IS NULL
             AND NOT EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)"#,
        id
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(payee_id) = payee_id else {
        return Ok(());
    };
    let row = NewRow { id, payee_id };
    for step in STEPS {
        if let Some(outcome) = step.run(tx, &row).await? {
            return decide(tx, row.id, outcome).await;
        }
    }
    Ok(())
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

/// The payee history vote over every other row of the payee, as they are now.
async fn history(tx: &mut SqliteConnection, row: &NewRow) -> Result<Outcome, Error> {
    let stored = sqlx::query_scalar!("SELECT review_mode FROM payees WHERE id = ?", row.payee_id)
        .fetch_one(&mut *tx)
        .await?;
    let mode: ReviewMode = stored.parse().map_err(|_| Error::Unreadable {
        what: "a review mode",
        value: stored.clone(),
    })?;
    let past: Vec<Past<i64>> = sqlx::query!(
        r#"SELECT category_id, categorized_by,
             EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)
               AS "split!: bool"
           FROM transactions t WHERE payee_id = ? AND id <> ?
           ORDER BY date, id"#,
        row.payee_id,
        row.id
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
    .collect();

    let decision = history_vote::decide(mode, &past);
    let mut names = HashMap::new();
    for &id in decision.suggestions() {
        let name = sqlx::query_scalar!("SELECT name FROM categories WHERE id = ?", id)
            .fetch_one(&mut *tx)
            .await?;
        names.insert(id, name);
    }
    let reason = decision.reason(|id| names.get(id).map_or("", String::as_str));
    Ok(match decision {
        history_vote::Decision::Apply { category, .. } => Outcome::Apply {
            category_id: category,
            by: "history",
            reason,
        },
        history_vote::Decision::Review { .. } => Outcome::Review { reason },
    })
}

#[cfg(test)]
#[path = "pipeline_tests.rs"]
mod tests;
