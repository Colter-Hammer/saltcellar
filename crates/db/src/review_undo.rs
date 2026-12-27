//! Review's **Undo** (docs/spec/m3-categorization-review.md#review): a row that had no category
//! goes back to exactly what it was before a person gave it one, split it or made it a transfer. What it was is kept
//! in `review_undos` when they do; one step back per row *(agent)*.

use sqlx::SqliteConnection;

use crate::{Error, SqlitePool, stamp};

#[derive(Debug, thiserror::Error)]
pub enum ReviewUndoError {
    #[error("there's no such transaction")]
    NotFound,
    /// Nothing to undo, someone else decided it, or the row changed since.
    #[error("the transaction's category can't be undone")]
    CantUndo,
    #[error(transparent)]
    Db(#[from] Error),
}

impl From<sqlx::Error> for ReviewUndoError {
    fn from(error: sqlx::Error) -> Self {
        ReviewUndoError::Db(Error::Sqlx(error))
    }
}

/// Keeps what row `id` is now, just before login `user_id` categorizes it, splits it or
/// makes it a transfer at `at`, if it has no category and isn't split; otherwise does nothing.
pub(crate) async fn keep(
    tx: &mut SqliteConnection,
    id: i64,
    user_id: i64,
    at: jiff::Timestamp,
) -> Result<(), sqlx::Error> {
    let at = stamp(at);
    sqlx::query!(
        "INSERT OR REPLACE INTO review_undos (transaction_id, previous_by, previous_reason,
             previous_updated_at, previous_updated_by, user_id, decided_at)
         SELECT t.id, t.categorized_by, t.categorization_reason, t.updated_at, t.updated_by, ?2, ?3
         FROM transactions t
         WHERE t.id = ?1 AND t.category_id IS NULL
           AND NOT EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)",
        id,
        user_id,
        at
    )
    .execute(tx)
    .await?;
    Ok(())
}

/// Takes back the category, split or transfer login `user_id` gave row `id` while it had none: the
/// row, its split lines and its feedback are as they were. A row that had become the transfer's
/// other side goes through the pipeline's steps after transfer detection at `now` *(agent)*.
///
/// # Errors
/// As [`ReviewUndoError`]; nothing changes then.
pub async fn undo_review(
    pool: &SqlitePool,
    id: i64,
    user_id: i64,
    now: jiff::Timestamp,
) -> Result<(), ReviewUndoError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query_scalar!("SELECT id FROM transactions WHERE id = ?", id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ReviewUndoError::NotFound)?;
    let kept = sqlx::query!(
        "SELECT u.previous_by, u.previous_reason, u.previous_updated_at, u.previous_updated_by,
             u.decided_at
         FROM review_undos u JOIN transactions t ON t.id = u.transaction_id
         WHERE t.id = ? AND u.user_id = ? AND t.updated_by = u.user_id
           AND t.updated_at = u.decided_at
           AND NOT EXISTS (SELECT 1 FROM transfers tr
                           WHERE (tr.from_txn_id = t.id OR tr.to_txn_id = t.id)
                             AND NOT (tr.matched_by = 'manual' AND tr.confirmed_by = u.user_id))",
        id,
        user_id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ReviewUndoError::CantUndo)?;

    let other = crate::transfers::leg_of(&mut tx, id)
        .await?
        .and_then(|leg| leg.other);
    crate::transfers::unpair(&mut tx, id).await?;
    sqlx::query!(
        "DELETE FROM transaction_splits WHERE transaction_id = ?",
        id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE transactions
         SET category_id = NULL, categorized_by = ?, categorization_reason = ?, updated_at = ?,
             updated_by = ?, needs_pipeline = 0
         WHERE id = ?",
        kept.previous_by,
        kept.previous_reason,
        kept.previous_updated_at,
        kept.previous_updated_by,
        id
    )
    .execute(&mut *tx)
    .await?;
    // It was a slip, not a correction to learn from.
    sqlx::query!(
        "DELETE FROM categorization_feedback
         WHERE transaction_id = ? AND user_id = ? AND created_at = ?",
        id,
        user_id,
        kept.decided_at
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!("DELETE FROM review_undos WHERE transaction_id = ?", id)
        .execute(&mut *tx)
        .await?;
    if let Some(other) = other {
        let today = crate::pipeline::today(&mut tx, now).await?;
        crate::pipeline::run_without(&mut tx, today, &[other]).await?;
    }
    crate::rule_suggestions::refresh(&mut tx, id).await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
#[path = "review_undo_tests.rs"]
mod tests;
