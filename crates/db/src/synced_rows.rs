//! What a sync run writes into one account's rows (docs/spec/m2-bank-data.md#matching-a-synced-row
//! and #rows-the-bank-stops-sending): each row the feed sent matched to a stored one (or not) by
//! `domain::matching`, then the rows the bank stopped sending: pending ones counted and removed at
//! two misses, posted ones flagged `not_seen_at_bank`. Also deleting a synced row
//! (#deleting-a-synced-row), whose id is kept so the window never brings it back.
//!
//! The household's fields (payee, category, splits, memo, tags, exclude-from-budget) are never
//! touched once a row exists.

use std::collections::BTreeSet;

use domain::Date;
use domain::feed::SyncedRow;
use domain::matching::{Match, StoredRow, match_rows};
use jiff::{SignedDuration, Timestamp};

use crate::balances::{RowChange, move_opening_back, record_change};
use crate::{Error, SqlitePool, stamp};

/// What applying one account's rows did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Applied {
    pub added: u64,
    /// Rows whose sync-owned fields or bank id changed.
    pub updated: u64,
}

/// Runs in a row a pending row may be missing before it is removed.
const PENDING_MISSES: i64 = 2;
/// Days after the window's start before a missing posted row counts *(agent)*: rows transacted
/// before the window that posted inside it are cut by the Bridge.
const WINDOW_MARGIN_DAYS: i32 = 5;
/// How long a posted row may go unseen before it is flagged.
const NOT_SEEN_FOR: SignedDuration = SignedDuration::from_hours(7 * 24);

/// Applies the rows the feed sent for account `account_id` in a run that succeeded for it, seen
/// at `now`, in one transaction. `rows` is everything this run's response(s) held for the
/// account, and `window_start` the UTC date the earliest request started on.
///
/// Each row: an id the household deleted is skipped; otherwise it is matched
/// (`domain::matching`) and a matched stored row takes the feed's id, amount, date, status and
/// raw description, becoming the provider's; an unmatched one is inserted with a payee found by
/// alias or exact name, or made (docs/spec/m2-bank-data.md#payees-for-synced-rows-agent). A
/// split row whose amount changes is flagged `amount_changed_split`, never adjusted.
///
/// Then the rows the response didn't hold: a pending row's miss count goes up, and at two it is
/// removed, kept in `dropped_transactions` (`user_edited` when the household had touched it); a
/// posted provider row dated at least 5 days into the window and unseen for 7 days is flagged
/// `not_seen_at_bank`, its `last_seen_at` kept. A flagged row that comes back loses the flag.
/// Last, a manual row no bank row has adopted is flagged `not_seen_at_bank` once its date is more
/// than 14 days before `now`'s UTC date *(agent)*, and loses the flag if an edit brings it back
/// inside them. A row the household kept (**Keep**, or restored) is neither counted nor flagged.
/// Dropped rows older than 30 days are pruned.
///
/// Then the pipeline runs over the new rows.
///
/// # Errors
/// If the database fails.
pub async fn apply_synced_rows(
    pool: &SqlitePool,
    account_id: i64,
    rows: &[SyncedRow],
    window_start: Date,
    now: Timestamp,
) -> Result<Applied, Error> {
    let applied = apply(pool, None, account_id, rows, window_start, now).await?;
    crate::run_pipeline(pool, now).await?;
    Ok(applied)
}

/// [`apply_synced_rows`] for run `run_id`, which records each row it adds, changes or drops
/// (`sync_row_changes`), so a drift flag can list them as suspect rows. Older rows than the
/// account's opening balance (a back-fill onto an account that had history) move it back, so
/// drift doesn't change (docs/spec/m2-bank-data.md#balances). The new rows are only marked for the
/// pipeline: [`crate::run_pipeline`] takes them once the run's every account is in.
///
/// # Errors
/// If the database fails; nothing is written then.
pub async fn apply_synced_rows_in_run(
    pool: &SqlitePool,
    run_id: i64,
    account_id: i64,
    rows: &[SyncedRow],
    window_start: Date,
    now: Timestamp,
) -> Result<Applied, Error> {
    apply(pool, Some(run_id), account_id, rows, window_start, now).await
}

async fn apply(
    pool: &SqlitePool,
    run: Option<i64>,
    account_id: i64,
    rows: &[SyncedRow],
    window_start: Date,
    now: Timestamp,
) -> Result<Applied, Error> {
    let at = stamp(now);
    let mut applied = Applied::default();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;

    let deleted: BTreeSet<String> = sqlx::query_scalar!(
        "SELECT external_id FROM deleted_bank_rows WHERE account_id = ?",
        account_id
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .collect();
    let rows: Vec<SyncedRow> = rows
        .iter()
        .filter(|row| !deleted.contains(&row.external_id))
        .cloned()
        .collect();
    let ids = serde_json::Value::from(
        rows.iter()
            .map(|row| row.external_id.as_str())
            .collect::<Vec<_>>(),
    )
    .to_string();

    let stored = candidates(&mut tx, account_id, &rows, &ids).await?;
    for (row, found) in rows.iter().zip(match_rows(&rows, &stored)) {
        let (id, change) = match found {
            Match::SameId(id) => {
                if !take_over(&mut tx, id, account_id, row, &at).await? {
                    continue;
                }
                (id, RowChange::Changed)
            }
            Match::Posts(id) | Match::Reissued(id) | Match::Adopts(id) => {
                take_over(&mut tx, id, account_id, row, &at).await?;
                crate::transfers::adopted(&mut tx, id).await?;
                (id, RowChange::Changed)
            }
            Match::PossibleDuplicate(of) => {
                let flag = Some(("possible_duplicate", of));
                let id = insert(&mut tx, account_id, row, flag, &at).await?;
                (id, RowChange::Added)
            }
            Match::PossibleManualMatch(of) => {
                let flag = Some(("possible_manual_match", of));
                let id = insert(&mut tx, account_id, row, flag, &at).await?;
                (id, RowChange::Added)
            }
            Match::New => {
                let id = insert(&mut tx, account_id, row, None, &at).await?;
                (id, RowChange::Added)
            }
        };
        match change {
            RowChange::Added => applied.added += 1,
            _ => applied.updated += 1,
        }
        if let Some(run) = run {
            record_change(&mut tx, run, account_id, id, change).await?;
        }
    }

    missed_pending(&mut tx, run, account_id, &ids, &at).await?;
    let from = window_start
        .plus_days(WINDOW_MARGIN_DAYS)
        .unwrap_or(window_start)
        .to_string();
    let unseen_since = stamp(now - NOT_SEEN_FOR);
    sqlx::query!(
        "UPDATE transactions SET sync_flag = 'not_seen_at_bank'
         WHERE account_id = ? AND source = 'provider' AND status = 'posted'
           AND external_id IS NOT NULL
           AND external_id NOT IN (SELECT value FROM json_each(?))
           AND date >= ? AND last_seen_at < ? AND sync_flag IS NULL
           AND kept_by_household = 0",
        account_id,
        ids,
        from,
        unseen_since
    )
    .execute(&mut *tx)
    .await?;

    sqlx::query!(
        "UPDATE transactions
         SET sync_flag = CASE WHEN date < date(?, '-14 days')
                              THEN 'not_seen_at_bank' END
         WHERE account_id = ? AND source = 'manual' AND external_id IS NULL
           AND (sync_flag IS NULL OR sync_flag = 'not_seen_at_bank')
           AND kept_by_household = 0",
        at,
        account_id
    )
    .execute(&mut *tx)
    .await?;

    crate::dropped::prune(&mut tx, now).await?;
    if run.is_some() {
        move_opening_back(&mut tx, account_id).await?;
    }
    crate::rule_suggestions::recheck(&mut tx).await?;

    tx.commit().await?;
    Ok(applied)
}

/// The account's stored rows that `rows` could match: those carrying one of their ids (`ids`, a
/// JSON array), and every row dated from a week before the earliest of them.
async fn candidates(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    account_id: i64,
    rows: &[SyncedRow],
    ids: &str,
) -> Result<Vec<StoredRow>, Error> {
    let Some(earliest) = rows.iter().map(|row| row.date).min() else {
        return Ok(Vec::new());
    };
    let from = domain::matching::earliest_candidate(earliest)
        .unwrap_or(earliest)
        .to_string();
    let found = sqlx::query!(
        r#"SELECT id AS "id!: i64", external_id, date, amount_minor, status, raw_description,
             source
           FROM transactions
           WHERE account_id = ?
             AND (date >= ? OR external_id IN (SELECT value FROM json_each(?)))"#,
        account_id,
        from,
        ids
    )
    .fetch_all(&mut **tx)
    .await?;
    found
        .into_iter()
        .map(|row| {
            Ok(StoredRow {
                id: row.id,
                external_id: row.external_id,
                date: row.date.parse().map_err(|_| Error::Unreadable {
                    what: "a transaction date",
                    value: row.date.clone(),
                })?,
                amount: domain::Money::from_minor(row.amount_minor),
                pending: row.status == "pending",
                raw_description: row.raw_description,
                imported: row.source == "import",
                manual: row.source == "manual",
            })
        })
        .collect()
}

/// Gives stored row `id` the feed row's id and sync-owned fields; it becomes the provider's. A
/// `not_seen_at_bank` flag goes, since the bank sent it. Resolves to whether any of the
/// sync-owned fields changed.
async fn take_over(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: i64,
    account_id: i64,
    row: &SyncedRow,
    at: &str,
) -> Result<bool, Error> {
    let date = row.date.to_string();
    let amount = row.amount.minor();
    let status = if row.pending { "pending" } else { "posted" };
    let key = domain::import::dedupe_key(account_id, row.date, row.amount, &row.raw_description);
    let stored = sqlx::query!(
        r#"SELECT date, amount_minor, status, raw_description,
             EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)
               AS "split!: bool"
           FROM transactions t WHERE id = ?"#,
        id
    )
    .fetch_one(&mut **tx)
    .await?;
    let changed = stored.date != date
        || stored.amount_minor != amount
        || stored.status != status
        || stored.raw_description != row.raw_description;
    let split_off = stored.split && stored.amount_minor != amount;
    sqlx::query!(
        "UPDATE transactions
         SET external_id = ?, source = 'provider', date = ?, amount_minor = ?, status = ?,
             raw_description = ?, dedupe_key = ?, last_seen_at = ?, pending_miss_count = 0,
             updated_at = CASE WHEN ? THEN ? ELSE updated_at END,
             sync_flag = CASE WHEN ? THEN 'amount_changed_split'
                              WHEN sync_flag = 'not_seen_at_bank' THEN NULL
                              ELSE sync_flag END
         WHERE id = ?",
        row.external_id,
        date,
        amount,
        status,
        row.raw_description,
        key,
        at,
        changed,
        at,
        split_off,
        id
    )
    .execute(&mut **tx)
    .await?;
    if stored.amount_minor != amount {
        crate::transfers::leg_changed(tx, id).await?;
    }
    Ok(changed)
}

/// Inserts the feed row as the provider's, with `flag` (`possible_duplicate` or
/// `possible_manual_match`, and the row it points at) when given. Resolves to its id.
async fn insert(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    account_id: i64,
    row: &SyncedRow,
    flag: Option<(&str, i64)>,
    at: &str,
) -> Result<i64, Error> {
    let date = row.date.to_string();
    let amount = row.amount.minor();
    let status = if row.pending { "pending" } else { "posted" };
    let key = domain::import::dedupe_key(account_id, row.date, row.amount, &row.raw_description);
    let (flag, duplicate_of) = flag.unzip();
    let payee = crate::payee_for_new_row(tx, &row.raw_description, Some(&row.payee_text)).await?;
    let id = sqlx::query_scalar!(
        r#"INSERT INTO transactions
           (account_id, date, amount_minor, status, payee_id, raw_description, source,
            external_id, dedupe_key, last_seen_at, sync_flag, possible_duplicate_of, needs_pipeline)
         VALUES (?, ?, ?, ?, ?, ?, 'provider', ?, ?, ?, ?, ?, 1)
         RETURNING id AS "id!: i64""#,
        account_id,
        date,
        amount,
        status,
        payee,
        row.raw_description,
        row.external_id,
        key,
        at,
        flag,
        duplicate_of
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(id)
}

/// Counts a miss on each pending row of the account with a bank id not in `ids` (a JSON array),
/// and removes those that reach two.
async fn missed_pending(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    run: Option<i64>,
    account_id: i64,
    ids: &str,
    at: &str,
) -> Result<(), Error> {
    let missed = sqlx::query!(
        r#"UPDATE transactions SET pending_miss_count = pending_miss_count + 1
           WHERE account_id = ? AND status = 'pending' AND external_id IS NOT NULL
             AND kept_by_household = 0
             AND external_id NOT IN (SELECT value FROM json_each(?))
           RETURNING id AS "id!: i64", pending_miss_count"#,
        account_id,
        ids
    )
    .fetch_all(&mut **tx)
    .await?;
    for row in missed {
        if row.pending_miss_count >= PENDING_MISSES {
            if let Some(run) = run {
                record_change(tx, run, account_id, row.id, RowChange::Dropped).await?;
            }
            drop_row(tx, row.id, at).await?;
        }
    }
    Ok(())
}

/// Removes pending row `id` the bank stopped sending, keeping it whole in
/// `dropped_transactions`: `user_edited` when the household categorized it by hand, edited it,
/// gave it a memo, a split or a tag, or excluded it from budgets *(agent)*.
pub(crate) async fn drop_row(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: i64,
    at: &str,
) -> Result<(), Error> {
    sqlx::query!(
        r#"INSERT INTO dropped_transactions (account_id, snapshot, user_edited, dropped_at)
           SELECT t.account_id,
             json_object(
               'transaction', json_object(
                 'id', t.id, 'date', t.date, 'amount_minor', t.amount_minor,
                 'status', t.status, 'payee_id', t.payee_id,
                 'raw_description', t.raw_description, 'bank_category', t.bank_category,
                 'memo', t.memo, 'category_id', t.category_id,
                 'exclude_from_budget', t.exclude_from_budget,
                 'payee_edited', t.payee_edited, 'memo_edited', t.memo_edited, 'tags_edited', t.tags_edited,
                 'categorized_by', t.categorized_by,
                 'categorization_reason', t.categorization_reason, 'source', t.source,
                 'external_id', t.external_id, 'dedupe_key', t.dedupe_key,
                 'last_seen_at', t.last_seen_at, 'sync_flag', t.sync_flag,
                 'created_at', t.created_at, 'updated_at', t.updated_at,
                 'updated_by', t.updated_by,
                 'transfer_leg', EXISTS (SELECT 1 FROM transfers tr
                   WHERE tr.from_txn_id = t.id OR tr.to_txn_id = t.id)
                   OR t.awaiting_transfer_until IS NOT NULL),
               'splits', json((SELECT json_group_array(json_object(
                   'category_id', s.category_id, 'amount_minor', s.amount_minor,
                   'memo', s.memo))
                 FROM transaction_splits s WHERE s.transaction_id = t.id)),
               'tags', json((SELECT json_group_array(g.tag_id)
                 FROM transaction_tags g WHERE g.transaction_id = t.id)),
               'recheck_keep', (SELECT json_object('by', k.kept_by, 'at', k.kept_at)
                 FROM recheck_keeps k WHERE k.transaction_id = t.id)),
             t.categorized_by IS 'user' OR t.updated_by IS NOT NULL OR t.memo IS NOT NULL
               OR t.exclude_from_budget = 1
               OR EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)
               OR EXISTS (SELECT 1 FROM transaction_tags g WHERE g.transaction_id = t.id),
             ?
           FROM transactions t WHERE t.id = ?"#,
        at,
        id
    )
    .execute(&mut **tx)
    .await?;
    remove(tx, id).await
}

/// Deletes row `id`; a row flagged as a possible duplicate of it isn't one any more. The other leg
/// of its transfer may be marked for the pipeline (`transfers::leg_goes`), which the caller runs.
pub(crate) async fn remove(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: i64,
) -> Result<(), Error> {
    sqlx::query!(
        "UPDATE transactions
         SET possible_duplicate_of = NULL,
             sync_flag = CASE WHEN sync_flag IN ('possible_duplicate', 'possible_manual_match')
                              THEN NULL ELSE sync_flag END
         WHERE possible_duplicate_of = ?",
        id
    )
    .execute(&mut **tx)
    .await?;
    crate::transfers::leg_goes(tx, id).await?;
    // Its splits, tags and a transfer with no other leg go with it (ON DELETE CASCADE).
    sqlx::query!("DELETE FROM transactions WHERE id = ?", id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// Why a row can't be deleted as a bank row.
#[derive(Debug, thiserror::Error)]
pub enum DeleteBankRowError {
    #[error("there's no such transaction")]
    NotFound,
    /// It has no bank id: nothing for sync to bring back.
    #[error("the transaction has no bank id")]
    NotFromBank,
    #[error(transparent)]
    Db(#[from] Error),
}

impl From<sqlx::Error> for DeleteBankRowError {
    fn from(error: sqlx::Error) -> Self {
        DeleteBankRowError::Db(Error::Sqlx(error))
    }
}

/// Deletes row `id`, which carries a bank id, for login `user_id` at `now`. Its id goes into
/// `deleted_bank_rows`, so the next sync skips it instead of bringing it back.
///
/// # Errors
/// [`DeleteBankRowError::NotFound`], [`DeleteBankRowError::NotFromBank`], or if the database
/// fails; nothing is deleted then.
pub async fn delete_bank_row(
    pool: &SqlitePool,
    id: i64,
    user_id: i64,
    now: Timestamp,
) -> Result<(), DeleteBankRowError> {
    let at = stamp(now);
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let found = sqlx::query!(
        "SELECT account_id, external_id FROM transactions WHERE id = ?",
        id
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(found) = found else {
        return Err(DeleteBankRowError::NotFound);
    };
    let Some(external_id) = found.external_id else {
        return Err(DeleteBankRowError::NotFromBank);
    };
    sqlx::query!(
        "INSERT INTO deleted_bank_rows (account_id, external_id, deleted_by, deleted_at)
         VALUES (?, ?, ?, ?)
         ON CONFLICT (account_id, external_id) DO NOTHING",
        found.account_id,
        external_id,
        user_id,
        at
    )
    .execute(&mut *tx)
    .await?;
    remove(&mut tx, id).await?;
    let today = crate::pipeline::today(&mut tx, now).await?;
    crate::pipeline::run(&mut tx, today).await?;
    crate::rule_suggestions::recheck(&mut tx).await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
#[path = "synced_rows_tests.rs"]
mod tests;
