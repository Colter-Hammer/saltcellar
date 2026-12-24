//! The Transfers screen (docs/spec/m3-categorization-review.md#transfers-screen): the Transfer
//! candidates and recent matched transfers, and what the household decides about each.

use sqlx::SqliteConnection;

use crate::{Error, SqlitePool};

/// How many matched transfers the screen lists, besides the flagged ones *(agent)*.
const RECENT: i64 = 50;

/// One side of a transfer, as its row is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferLeg {
    pub transaction_id: i64,
    /// `YYYY-MM-DD`.
    pub date: String,
    pub amount_minor: i64,
    pub payee: Option<String>,
    pub raw_description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transfer {
    pub id: i64,
    /// The names of the accounts the money left and entered.
    pub from_account: String,
    pub to_account: String,
    /// `None` when that side has no row, or lost it.
    pub from: Option<TransferLeg>,
    pub to: Option<TransferLeg>,
    /// The sides stopped being equal and opposite, or one was deleted.
    pub mismatch: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transfers {
    /// Suggested pairs, newest first.
    pub candidates: Vec<Transfer>,
    /// Matched ones: every flagged one, then the [`RECENT`] newest others.
    pub matched: Vec<Transfer>,
}

#[derive(Debug, thiserror::Error)]
pub enum TransferError {
    #[error("there's no such transfer")]
    NotFound,
    /// A candidate that has been confirmed since, or a matched one that's only a candidate.
    #[error("the transfer was decided already, or isn't yet")]
    Changed,
    #[error(transparent)]
    Db(#[from] Error),
}

impl From<sqlx::Error> for TransferError {
    fn from(error: sqlx::Error) -> Self {
        TransferError::Db(Error::Sqlx(error))
    }
}

/// Both lists of the screen. A one-legged transfer still waiting for its other row, or into a
/// balances-only account, isn't a matched pair, so it isn't listed *(agent)*.
///
/// # Errors
/// If the database fails.
pub async fn transfers(pool: &SqlitePool) -> Result<Transfers, Error> {
    let mut tx = pool.begin().await?;
    Ok(Transfers {
        candidates: listed(&mut tx, "suggested").await?,
        matched: listed(&mut tx, "confirmed").await?,
    })
}

async fn listed(tx: &mut SqliteConnection, state: &str) -> Result<Vec<Transfer>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"SELECT tr.id AS "id!: i64", fa.name AS from_account, ta.name AS to_account,
             tr.mismatch_flag AS "mismatch!: bool",
             f.id AS "from_id?: i64", f.date AS "from_date?", f.amount_minor AS "from_amount?: i64",
             fp.name AS "from_payee?", f.raw_description AS "from_text?",
             t.id AS "to_id?: i64", t.date AS "to_date?", t.amount_minor AS "to_amount?: i64",
             tp.name AS "to_payee?", t.raw_description AS "to_text?"
           FROM transfers tr
           JOIN accounts fa ON fa.id = tr.from_account_id
           JOIN accounts ta ON ta.id = tr.to_account_id
           LEFT JOIN transactions f ON f.id = tr.from_txn_id
           LEFT JOIN payees fp ON fp.id = f.payee_id
           LEFT JOIN transactions t ON t.id = tr.to_txn_id
           LEFT JOIN payees tp ON tp.id = t.payee_id
           WHERE tr.state = ?1
             AND (tr.mismatch_flag = 1 OR (f.id IS NOT NULL AND t.id IS NOT NULL))
           ORDER BY tr.mismatch_flag DESC,
             max(coalesce(f.date, t.date), coalesce(t.date, f.date)) DESC, tr.id DESC
           LIMIT CASE WHEN ?1 = 'suggested' THEN -1
             ELSE ?2 + (SELECT count(*) FROM transfers WHERE mismatch_flag = 1) END"#,
        state,
        RECENT
    )
    .fetch_all(tx)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Transfer {
            id: row.id,
            from_account: row.from_account,
            to_account: row.to_account,
            from: leg(
                row.from_id,
                row.from_date,
                row.from_amount,
                row.from_payee,
                row.from_text,
            ),
            to: leg(
                row.to_id,
                row.to_date,
                row.to_amount,
                row.to_payee,
                row.to_text,
            ),
            mismatch: row.mismatch,
        })
        .collect())
}

fn leg(
    id: Option<i64>,
    date: Option<String>,
    amount_minor: Option<i64>,
    payee: Option<String>,
    raw_description: Option<String>,
) -> Option<TransferLeg> {
    Some(TransferLeg {
        transaction_id: id?,
        date: date?,
        amount_minor: amount_minor?,
        payee,
        raw_description: raw_description?,
    })
}

/// Confirms Transfer candidate `id`, by login `user_id`. Neither leg has a category from here on, a
/// manual one's typed category included.
///
/// # Errors
/// [`TransferError::NotFound`], [`TransferError::Changed`] if it's confirmed already, or if the
/// database fails; nothing changes then.
pub async fn confirm_transfer(
    pool: &SqlitePool,
    id: i64,
    user_id: i64,
) -> Result<(), TransferError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let (from, to) = legs_of(&mut tx, id, "suggested").await?;
    sqlx::query!(
        "UPDATE transfers SET state = 'confirmed', confirmed_by = ? WHERE id = ?",
        user_id,
        id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE transactions
         SET category_id = NULL, categorized_by = 'transfer', categorization_reason = ?
         WHERE id IN (?, ?)",
        crate::transfers::MATCHED,
        from,
        to
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// **Not a transfer**: takes Transfer candidate `id` apart at `now`. Its legs go through the rest of
/// the pipeline, and aren't paired with each other again.
///
/// # Errors
/// As [`confirm_transfer`].
pub async fn reject_transfer(
    pool: &SqlitePool,
    id: i64,
    now: jiff::Timestamp,
) -> Result<(), TransferError> {
    take_apart(pool, id, "suggested", now).await
}

/// **Unmatch**: as [`reject_transfer`], for a matched transfer, whoever matched it.
///
/// # Errors
/// [`TransferError::NotFound`], [`TransferError::Changed`] if it's only a candidate, or if the
/// database fails; nothing changes then.
pub async fn unmatch_transfer(
    pool: &SqlitePool,
    id: i64,
    now: jiff::Timestamp,
) -> Result<(), TransferError> {
    take_apart(pool, id, "confirmed", now).await
}

async fn take_apart(
    pool: &SqlitePool,
    id: i64,
    state: &str,
    now: jiff::Timestamp,
) -> Result<(), TransferError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let (from, to) = legs_of(&mut tx, id, state).await?;
    sqlx::query!("DELETE FROM transfers WHERE id = ?", id)
        .execute(&mut *tx)
        .await?;
    if from.is_some() && to.is_some() {
        sqlx::query!(
            "INSERT OR IGNORE INTO rejected_transfers (from_txn_id, to_txn_id) VALUES (?, ?)",
            from,
            to
        )
        .execute(&mut *tx)
        .await?;
    }
    // A manual candidate keeps the category typed with it. A typed Transfer to… has none, and is
    // the person's no longer.
    sqlx::query!(
        "UPDATE transactions
         SET categorized_by = NULL, categorization_reason = NULL, needs_pipeline = 1
         WHERE id IN (?, ?) AND category_id IS NULL",
        from,
        to
    )
    .execute(&mut *tx)
    .await?;
    let today = crate::pipeline::today(&mut tx, now).await?;
    let legs: Vec<i64> = [from, to].into_iter().flatten().collect();
    crate::pipeline::run_without(&mut tx, today, &legs).await?;
    tx.commit().await?;
    Ok(())
}

/// The legs of transfer `id`, which must be in `state`.
async fn legs_of(
    tx: &mut SqliteConnection,
    id: i64,
    state: &str,
) -> Result<(Option<i64>, Option<i64>), TransferError> {
    let found = sqlx::query!(
        "SELECT from_txn_id, to_txn_id, state FROM transfers WHERE id = ?",
        id
    )
    .fetch_optional(tx)
    .await?
    .ok_or(TransferError::NotFound)?;
    if found.state != state {
        return Err(TransferError::Changed);
    }
    Ok((found.from_txn_id, found.to_txn_id))
}
