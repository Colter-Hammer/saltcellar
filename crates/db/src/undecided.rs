//! From Actual, undecided (docs/spec/m1-ledger-import.md#from-actual-undecided): the imported rows
//! whose Actual category was left on "Decide later", grouped by that category, and giving a whole
//! group its category. A row is undecided while its import isn't undone and it has no category,
//! no split lines and no transfer.

use domain::Money;

use crate::categorize::{Decision, assign, category_exists};
use crate::{Error, SqlitePool};

/// The Actual category some undecided rows came in under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndecidedGroup {
    /// The category's name in Actual; empty if the export didn't keep it.
    pub actual_category: String,
    pub rows: i64,
    /// Their amounts summed, signed.
    pub total: Money,
}

/// Every Actual category with undecided rows, by name ignoring case.
///
/// # Errors
/// If the database fails.
pub async fn undecided_groups(pool: &SqlitePool) -> Result<Vec<UndecidedGroup>, Error> {
    let groups = sqlx::query!(
        r#"SELECT u.actual_category AS "actual_category!: String",
                  count(*) AS "rows!: i64",
                  coalesce(sum(t.amount_minor), 0) AS "total!: i64"
           FROM transactions t
           JOIN (SELECT ib.transaction_id AS id, min(coalesce(ib.source_category, '')) AS actual_category
                 FROM import_batch_rows ib JOIN import_batches b ON b.id = ib.batch_id
                 WHERE b.undone_at IS NULL AND ib.source_disposition = 'undecided'
                 GROUP BY ib.transaction_id) u ON u.id = t.id
           WHERE t.category_id IS NULL
             AND t.id NOT IN (SELECT transaction_id FROM transaction_splits)
             AND NOT EXISTS (SELECT 1 FROM transfers tr
                             WHERE tr.from_txn_id = t.id OR tr.to_txn_id = t.id)
           GROUP BY u.actual_category
           ORDER BY lower(u.actual_category), u.actual_category"#
    )
    .fetch_all(pool)
    .await?;
    Ok(groups
        .into_iter()
        .map(|group| UndecidedGroup {
            actual_category: group.actual_category,
            rows: group.rows,
            total: Money::from_minor(group.total),
        })
        .collect())
}

#[derive(Debug, thiserror::Error)]
pub enum DecideError {
    #[error("there's no such category")]
    NoSuchCategory,
    /// No undecided row is (still) waiting under that Actual category.
    #[error("there's no such undecided row")]
    NotUndecided,
    #[error(transparent)]
    Db(#[from] Error),
}

impl From<sqlx::Error> for DecideError {
    fn from(error: sqlx::Error) -> Self {
        DecideError::Db(Error::Sqlx(error))
    }
}

/// Gives every undecided row that came in under the Actual category `actual_category` the
/// category, all in one transaction. Returns how many rows moved.
///
/// # Errors
/// [`DecideError::NoSuchCategory`], or [`DecideError::NotUndecided`] if no row is waiting under
/// that Actual category; either leaves everything as it was.
pub async fn decide_group(
    pool: &SqlitePool,
    actual_category: &str,
    decision: &Decision<'_>,
) -> Result<u64, DecideError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    if !category_exists(&mut tx, decision.category_id).await? {
        return Err(DecideError::NoSuchCategory);
    }
    let ids = sqlx::query_scalar!(
        r#"SELECT id AS "id!: i64" FROM transactions t
           WHERE category_id IS NULL
             AND id NOT IN (SELECT transaction_id FROM transaction_splits)
             AND NOT EXISTS (SELECT 1 FROM transfers tr
                             WHERE tr.from_txn_id = t.id OR tr.to_txn_id = t.id)
             AND id IN (SELECT ib.transaction_id FROM import_batch_rows ib
                          JOIN import_batches b ON b.id = ib.batch_id
                        WHERE b.undone_at IS NULL AND ib.source_disposition = 'undecided'
                          AND coalesce(ib.source_category, '') = ?)"#,
        actual_category
    )
    .fetch_all(&mut *tx)
    .await?;
    if ids.is_empty() {
        return Err(DecideError::NotUndecided);
    }
    for &id in &ids {
        assign(&mut tx, id, decision, None).await?;
    }
    tx.commit().await?;
    Ok(ids.len() as u64)
}
