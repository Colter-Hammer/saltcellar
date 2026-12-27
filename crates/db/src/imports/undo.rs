//! Settings › Imports: the batches, and undoing one (docs/spec/m1-ledger-import.md#settings--imports).

use crate::{Error, SqlitePool, parse_stamp, stamp};

/// One import batch, as Settings › Imports lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    pub id: i64,
    pub imported_at: jiff::Timestamp,
    pub format: String,
    pub file_name: String,
    /// The importing login's display name; `None` if that login is gone.
    pub imported_by: Option<String>,
    pub added: i64,
    pub matched: i64,
    /// When it was undone, if it was.
    pub undone_at: Option<jiff::Timestamp>,
}

/// Every batch, the latest first.
///
/// # Errors
/// If the database fails or holds a timestamp it can't read.
pub async fn import_batches(pool: &SqlitePool) -> Result<Vec<Batch>, Error> {
    let rows = sqlx::query!(
        r#"SELECT b.id AS "id!: i64", b.imported_at, b.format, b.file_name,
                  u.display_name AS "imported_by?", b.added, b.matched, b.undone_at
           FROM import_batches b LEFT JOIN users u ON u.id = b.imported_by
           ORDER BY b.imported_at DESC, b.id DESC"#
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok(Batch {
                id: row.id,
                imported_at: parse_stamp(row.imported_at)?,
                format: row.format,
                file_name: row.file_name,
                imported_by: row.imported_by,
                added: row.added,
                matched: row.matched,
                undone_at: row.undone_at.map(parse_stamp).transpose()?,
            })
        })
        .collect()
}

/// What an undo removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Undone {
    pub rows_deleted: u64,
    pub accounts_deleted: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum UndoError {
    #[error("there's no such import")]
    NotFound,
    #[error("that import was already undone")]
    AlreadyUndone,
    /// Rows the batch inserted were changed since, and the undo wasn't confirmed.
    #[error("{0} rows were edited since the import")]
    Edited(u64),
    #[error(transparent)]
    Db(#[from] Error),
}

impl From<sqlx::Error> for UndoError {
    fn from(error: sqlx::Error) -> Self {
        UndoError::Db(Error::Sqlx(error))
    }
}

/// The transactions a batch inserted, as a subquery on its id (`?1`).
/// Not the rows sync has adopted since (`source = 'provider'`): those are the bank's now.
const INSERTED: &str = "(SELECT ib.transaction_id FROM import_batch_rows ib
   JOIN transactions t ON t.id = ib.transaction_id
   WHERE ib.batch_id = ?1 AND ib.outcome = 'inserted' AND t.source = 'import')";

/// The transactions an Actual batch matched and filled, as a subquery on its id (`?1`).
const MATCHED: &str = "(SELECT transaction_id FROM import_batch_rows
   WHERE batch_id = ?1 AND outcome = 'matched' AND prior_fields IS NOT NULL)";

/// Undoes a batch in one database transaction: deletes the rows it inserted with their split
/// lines, tags and transfers, restores `prior_fields` on the rows it matched (except what a person
/// set since), clears the bank categories it set, deletes the accounts it created that have no rows
/// left and that no transfer a person made and no rule names, and the tags its rows used that nothing else uses *(agent for tags)*, and marks it undone.
/// Categories stay. A payee its rows used goes only if nothing uses it now, this batch (or one
/// already undone) made it, and the household hasn't changed it since.
/// The Actual rules it suggested go too, unless a person settled them.
/// Rows sync has adopted since (`source = 'provider'`) stay, as the bank's own.
///
/// A row counts as edited when `categorized_by = 'user'` or it was updated after it was written
/// (`updated_by` set, or `updated_at` moved) *(agent)*. With edited rows, nothing happens unless
/// `confirmed`.
///
/// # Errors
/// [`UndoError::NotFound`], [`UndoError::AlreadyUndone`], or [`UndoError::Edited`] with the
/// count of edited rows when not `confirmed`; each leaves everything as it was.
pub async fn undo_import(
    pool: &SqlitePool,
    batch_id: i64,
    confirmed: bool,
    at: jiff::Timestamp,
) -> Result<Undone, UndoError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let batch = sqlx::query_scalar!(
        "SELECT undone_at FROM import_batches WHERE id = ?",
        batch_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    match batch {
        None => return Err(UndoError::NotFound),
        Some(Some(_)) => return Err(UndoError::AlreadyUndone),
        Some(None) => {}
    }

    let edited = sqlx::query_scalar!(
        r#"SELECT count(*) AS "edited!: i64" FROM transactions t
           JOIN import_batch_rows ib ON ib.transaction_id = t.id
           WHERE ib.batch_id = ? AND ib.outcome = 'inserted' AND t.source = 'import'
             AND (t.categorized_by = 'user' OR t.updated_by IS NOT NULL
                  OR t.updated_at <> t.created_at)"#,
        batch_id
    )
    .fetch_one(&mut *tx)
    .await?;
    if edited > 0 && !confirmed {
        return Err(UndoError::Edited(edited.unsigned_abs()));
    }

    // The payees and tags its rows used, new and matched, before the matched ones get theirs back.
    let used = Used::of(&mut tx, batch_id).await?;
    // First, so a matched row whose other leg goes gets its category back below.
    release_legs(&mut tx, batch_id).await?;
    restore_matched(&mut tx, batch_id).await?;
    clear_bank_categories(&mut tx, batch_id).await?;

    for statement in [
        "UPDATE transactions SET possible_duplicate_of = NULL WHERE possible_duplicate_of IN {INSERTED}",
        "DELETE FROM transaction_splits WHERE transaction_id IN {INSERTED}",
        "DELETE FROM transaction_tags WHERE transaction_id IN {INSERTED}",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(
            statement.replace("{INSERTED}", INSERTED),
        ))
        .bind(batch_id)
        .execute(&mut *tx)
        .await?;
    }
    // The batch's own row for each goes with it (ON DELETE CASCADE).
    let rows_deleted = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM transactions WHERE id IN {INSERTED}"
    )))
    .bind(batch_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    restore_openings(&mut tx, batch_id).await?;

    // A feed account attached to one of them waits in the new accounts prompt again *(agent)*.
    sqlx::query!(
        "UPDATE connection_accounts SET decision = 'pending', account_id = NULL
         WHERE account_id IN (SELECT id FROM accounts WHERE created_by_batch_id = ?
           AND NOT EXISTS (SELECT 1 FROM transactions WHERE account_id = accounts.id)
           AND NOT EXISTS (SELECT 1 FROM transfers
                           WHERE accounts.id IN (from_account_id, to_account_id))
           AND NOT EXISTS (SELECT 1 FROM v_rule_refs
                           WHERE kind = 'account' AND ref_id = accounts.id))",
        batch_id
    )
    .execute(&mut *tx)
    .await?;
    // Its snapshots go with the accounts (ON DELETE CASCADE).
    let accounts_deleted = sqlx::query!(
        "DELETE FROM accounts WHERE created_by_batch_id = ?
           AND NOT EXISTS (SELECT 1 FROM transactions WHERE account_id = accounts.id)
           AND NOT EXISTS (SELECT 1 FROM transfers
                           WHERE accounts.id IN (from_account_id, to_account_id))
           AND NOT EXISTS (SELECT 1 FROM v_rule_refs
                           WHERE kind = 'account' AND ref_id = accounts.id)",
        batch_id
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    used.delete_unused(&mut tx, batch_id).await?;

    let today = crate::pipeline::today(&mut tx, at).await?;
    let at = stamp(at);
    sqlx::query!(
        "UPDATE import_batches SET undone_at = ? WHERE id = ?",
        at,
        batch_id
    )
    .execute(&mut *tx)
    .await?;
    // The legs left over from pairs with its rows.
    crate::pipeline::run(&mut tx, today).await?;
    crate::rule_suggestions::import_undone(&mut tx, batch_id).await?;
    crate::rule_suggestions::recheck(&mut tx).await?;
    tx.commit().await?;
    Ok(Undone {
        rows_deleted,
        accounts_deleted,
    })
}

/// The transfers of the rows the batch brought come apart.
async fn release_legs(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    batch_id: i64,
) -> Result<(), Error> {
    let legs: Vec<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT from_txn_id FROM transfers WHERE from_txn_id IN {INSERTED}
         UNION SELECT to_txn_id FROM transfers WHERE to_txn_id IN {INSERTED}"
    )))
    .bind(batch_id)
    .fetch_all(&mut **tx)
    .await?;
    for leg in legs {
        crate::transfers::leg_undone(tx, leg).await?;
    }
    Ok(())
}

/// The rows the batch matched get back what it filled: their category and how and why it was
/// set, notes and payee, without the split lines and tags it added. What a person set stays
/// *(agent)*: a payee, memo or tags flagged as edited, and a category (with its split lines) that
/// is `categorized_by = 'user'`; so does being a transfer leg, which has none. One set before the import was never filled over, so keeping it
/// changes nothing.
async fn restore_matched(
    tx: &mut sqlx::SqliteConnection,
    batch_id: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "DELETE FROM transaction_splits WHERE transaction_id IN (
           SELECT transaction_id FROM import_batch_rows
           WHERE batch_id = ? AND outcome = 'matched'
             AND json_extract(prior_fields, '$.split_added') = 1)
           AND transaction_id NOT IN (SELECT id FROM transactions WHERE categorized_by = 'user')",
        batch_id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "DELETE FROM transaction_tags WHERE EXISTS (
           SELECT 1 FROM import_batch_rows ib, json_each(ib.prior_fields, '$.tags_added') added
           WHERE ib.batch_id = ? AND ib.outcome = 'matched' AND ib.prior_fields IS NOT NULL
             AND ib.transaction_id = transaction_tags.transaction_id
             AND added.value = transaction_tags.tag_id)
           AND transaction_id NOT IN (SELECT id FROM transactions WHERE tags_edited)",
        batch_id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query(sqlx::AssertSqlSafe(
        "UPDATE transactions SET
           category_id = CASE WHEN transactions.categorized_by IS 'user' OR {LEG}
             THEN transactions.category_id
             ELSE json_extract(ib.prior_fields, '$.category_id') END,
           categorized_by = CASE WHEN transactions.categorized_by IS 'user' OR {LEG}
             THEN transactions.categorized_by
             ELSE json_extract(ib.prior_fields, '$.categorized_by') END,
           categorization_reason = CASE WHEN transactions.categorized_by IS 'user' OR {LEG}
             THEN transactions.categorization_reason
             ELSE json_extract(ib.prior_fields, '$.categorization_reason') END,
           review_quiet = CASE WHEN transactions.categorized_by IS 'user' OR {LEG}
             THEN transactions.review_quiet
             ELSE coalesce(json_extract(ib.prior_fields, '$.review_quiet'),
               transactions.review_quiet) END,
           memo = CASE WHEN transactions.memo_edited THEN transactions.memo
             ELSE json_extract(ib.prior_fields, '$.memo') END,
           payee_id = CASE WHEN transactions.payee_edited THEN transactions.payee_id
             ELSE json_extract(ib.prior_fields, '$.payee_id') END
         FROM import_batch_rows ib
         WHERE ib.batch_id = ?1 AND ib.transaction_id = transactions.id
           AND ib.outcome = 'matched' AND ib.prior_fields IS NOT NULL"
            .replace(
                "{LEG}",
                "EXISTS (SELECT 1 FROM transfers tr WHERE tr.from_txn_id = transactions.id
                   OR tr.to_txn_id = transactions.id)",
            ),
    ))
    .bind(batch_id)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// An opening balance the import moved back over its rows goes back where it was.
async fn restore_openings(
    tx: &mut sqlx::SqliteConnection,
    batch_id: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE accounts SET opening_balance_minor = o.opening_balance_minor,
           opening_date = o.opening_date
         FROM import_batch_openings o
         WHERE o.batch_id = ? AND o.account_id = accounts.id",
        batch_id
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// Clears the bank categories the file gave, on rows that were there already or that sync has
/// adopted since.
async fn clear_bank_categories(
    tx: &mut sqlx::SqliteConnection,
    batch_id: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE transactions SET bank_category = NULL
         WHERE id IN (SELECT transaction_id FROM import_batch_rows
                      WHERE batch_id = ? AND set_bank_category = 1)",
        batch_id
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// The payees and tags a batch's rows used (the inserted ones, and those it gave matched rows), to
/// tidy once the rows are gone or have theirs back. A payee a person picked for a row is never one
/// of them, even when the row goes *(agent)*.
struct Used {
    payees: Vec<i64>,
    tags: Vec<i64>,
}

impl Used {
    async fn of(tx: &mut sqlx::SqliteConnection, batch_id: i64) -> Result<Used, sqlx::Error> {
        let payees = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT id FROM payees WHERE id IN
               (SELECT payee_id FROM transactions WHERE id IN {INSERTED} OR id IN {MATCHED}
                UNION SELECT json_extract(prior_fields, '$.filled_payee_id') FROM import_batch_rows
                      WHERE batch_id = ?1 AND outcome = 'matched')
             AND id NOT IN (SELECT payee_id FROM transactions
                            WHERE payee_edited AND payee_id IS NOT NULL)"
        )))
        .bind(batch_id)
        .fetch_all(&mut *tx)
        .await?;
        let tags = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT DISTINCT tag_id FROM transaction_tags WHERE transaction_id IN {INSERTED}
             UNION SELECT added.value FROM import_batch_rows ib,
               json_each(ib.prior_fields, '$.tags_added') added
             WHERE ib.batch_id = ?1 AND ib.outcome = 'matched' AND ib.prior_fields IS NOT NULL"
        )))
        .bind(batch_id)
        .fetch_all(&mut *tx)
        .await?;
        Ok(Used { payees, tags })
    }

    /// Deletes those no transaction, tagging or rule uses now (a payee's aliases go with it).
    async fn delete_unused(
        self,
        tx: &mut sqlx::SqliteConnection,
        batch_id: i64,
    ) -> Result<(), sqlx::Error> {
        for id in self.payees {
            sqlx::query!(
                "DELETE FROM payees WHERE id = ?1
                   AND (created_by_batch_id = ?2 OR created_by_batch_id IN
                        (SELECT id FROM import_batches WHERE undone_at IS NOT NULL))
                   AND NOT EXISTS (SELECT 1 FROM transactions WHERE payee_id = ?1)
                   AND NOT EXISTS (SELECT 1 FROM v_rule_refs WHERE kind = 'payee' AND ref_id = ?1)",
                id,
                batch_id
            )
            .execute(&mut *tx)
            .await?;
        }
        for id in self.tags {
            sqlx::query!(
                "DELETE FROM tags WHERE id = ?1
                   AND NOT EXISTS (SELECT 1 FROM transaction_tags WHERE tag_id = ?1)
                   AND NOT EXISTS (SELECT 1 FROM v_rule_refs WHERE kind = 'tag' AND ref_id = ?1)",
                id
            )
            .execute(&mut *tx)
            .await?;
        }
        Ok(())
    }
}
