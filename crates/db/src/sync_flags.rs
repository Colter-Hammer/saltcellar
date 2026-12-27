//! The household's answers to sync flags (docs/spec/m2-bank-data.md#sync-health-in-the-ui): each
//! flag on a row has its actions, and each action clears the flag.
//!
//! - `possible_duplicate`: **Merge** or **Keep both**.
//! - `possible_manual_match`: **Yes** (merge) or **No**.
//! - `not_seen_at_bank`: **Keep** here; **Delete** is the row's ordinary delete.
//! - `amount_changed_split`: fixing the split ([`set_splits`]).
//!
//! Merging *(agent)*: the flagged row, the newer one with the bank's id and amount, survives. It
//! takes the household's fields from the row it points at (category or split lines or transfer,
//! payee, memo, tags, exclude-from-budget), and that row is deleted. A `history` or `rule` category
//! only replaces none, `history` or `rule`; an `import` one never replaces `user`. A transfer leg
//! never has a category: a survivor that is one stays one, unless the app paired it on its own and
//! a person had decided the older row (its category, split or transfer), which wins; and a pair the
//! app made moves to the survivor unless that has a category of the household's. A payee, memo or tags a person set on only one of the two is that row's, even cleared.
//! A bank id the deleted row had goes into `deleted_bank_rows`, so sync never brings it back. Split
//! lines that no longer add up flag the
//! survivor `amount_changed_split`. Another row flagged a possible duplicate of the deleted one
//! points at the oldest other row it could be instead (same account, amount and status, dated
//! within 3 days, a similar description, not itself a new possible duplicate), so two rows
//! re-issued together are resolved one by one; with none, it is unflagged.

use domain::Money;
use domain::matching::similar_description;
use domain::transactions::{SyncFlag, lines_add_up};
use jiff::Timestamp;

use crate::categorize::{Decision, Had, assign, category_exists};
use crate::manual::Author;
use crate::transfers::{leg_of, unpair};
use crate::{Error, SqlitePool, stamp};

/// The household's answer to a row's sync flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// `possible_duplicate`: the same transaction; merge them.
    Merge,
    /// `possible_duplicate`: two transactions; keep both.
    KeepBoth,
    /// `possible_manual_match`: it is that manual entry; merge them, keeping the bank's amount.
    AcceptMatch,
    /// `possible_manual_match`: it isn't.
    RejectMatch,
    /// `not_seen_at_bank`: keep it, and stop asking.
    Keep,
}

impl Resolution {
    /// The flag this answers.
    fn answers(self) -> SyncFlag {
        match self {
            Resolution::Merge | Resolution::KeepBoth => SyncFlag::PossibleDuplicate,
            Resolution::AcceptMatch | Resolution::RejectMatch => SyncFlag::PossibleManualMatch,
            Resolution::Keep => SyncFlag::NotSeenAtBank,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ResolveError {
    #[error("there's no such transaction")]
    NotFound,
    /// The row doesn't carry the flag this answers (any more).
    #[error("the transaction doesn't have that flag")]
    NotFlagged,
    #[error(transparent)]
    Db(#[from] Error),
}

impl From<sqlx::Error> for ResolveError {
    fn from(error: sqlx::Error) -> Self {
        ResolveError::Db(Error::Sqlx(error))
    }
}

/// Answers row `id`'s sync flag with `resolution`, for login `user_id` at `now`, clearing it.
/// Resolves to the row to show after: `id` itself, which survives a merge.
///
/// # Errors
/// [`ResolveError::NotFound`], [`ResolveError::NotFlagged`] when its flag isn't the one
/// `resolution` answers, or if the database fails; nothing is written then.
pub async fn resolve_sync_flag(
    pool: &SqlitePool,
    id: i64,
    resolution: Resolution,
    user_id: i64,
    now: Timestamp,
) -> Result<i64, ResolveError> {
    let at = stamp(now);
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let found = sqlx::query!(
        "SELECT sync_flag, possible_duplicate_of FROM transactions WHERE id = ?",
        id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ResolveError::NotFound)?;
    let flag = found.sync_flag.as_deref().and_then(SyncFlag::from_stored);
    if flag != Some(resolution.answers()) {
        return Err(ResolveError::NotFlagged);
    }
    match resolution {
        Resolution::KeepBoth | Resolution::RejectMatch => {
            sqlx::query!(
                "UPDATE transactions
                 SET sync_flag = NULL, possible_duplicate_of = NULL, updated_at = ?,
                     updated_by = ?
                 WHERE id = ?",
                at,
                user_id,
                id
            )
            .execute(&mut *tx)
            .await?;
        }
        Resolution::Keep => {
            sqlx::query!(
                "UPDATE transactions
                 SET sync_flag = NULL, kept_by_household = 1, updated_at = ?, updated_by = ?
                 WHERE id = ?",
                at,
                user_id,
                id
            )
            .execute(&mut *tx)
            .await?;
        }
        Resolution::Merge | Resolution::AcceptMatch => {
            let other = found
                .possible_duplicate_of
                .ok_or(ResolveError::NotFlagged)?;
            merge(&mut tx, id, other, user_id, &at).await?;
            let today = crate::pipeline::today(&mut tx, now).await?;
            crate::pipeline::run(&mut tx, today).await?;
        }
    }
    crate::rule_suggestions::recheck(&mut tx).await?;
    tx.commit().await?;
    Ok(id)
}

/// Merges row `other` into row `survivor`: the survivor takes the household's fields from
/// `other`, which is deleted.
async fn merge(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    survivor: i64,
    other: i64,
    user_id: i64,
    at: &str,
) -> Result<(), Error> {
    let from = sqlx::query!(
        r#"SELECT account_id, external_id, payee_id, memo,
             exclude_from_budget AS "excluded!: bool",
             payee_edited AS "payee_edited!: bool", memo_edited AS "memo_edited!: bool",
             tags_edited AS "tags_edited!: bool"
           FROM transactions WHERE id = ?"#,
        other
    )
    .fetch_one(&mut **tx)
    .await?;
    take_category(tx, survivor, other).await?;
    // Tags set on only one of the two replace the other's; otherwise they're combined.
    sqlx::query!(
        "DELETE FROM transaction_tags WHERE transaction_id = ?1 AND ?2
           AND NOT (SELECT tags_edited FROM transactions WHERE id = ?1)",
        survivor,
        from.tags_edited
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "INSERT OR IGNORE INTO transaction_tags (transaction_id, tag_id)
         SELECT ?1, tag_id FROM transaction_tags WHERE transaction_id = ?2
           AND (?3 OR NOT (SELECT tags_edited FROM transactions WHERE id = ?1))",
        survivor,
        other,
        from.tags_edited
    )
    .execute(&mut **tx)
    .await?;
    if let Some(external_id) = &from.external_id {
        sqlx::query!(
            "INSERT INTO deleted_bank_rows (account_id, external_id, deleted_by, deleted_at)
             VALUES (?, ?, ?, ?)
             ON CONFLICT (account_id, external_id) DO NOTHING",
            from.account_id,
            external_id,
            user_id,
            at
        )
        .execute(&mut **tx)
        .await?;
    }
    repoint(tx, other, survivor).await?;
    // What isn't a transfer stays so for the row that's kept.
    sqlx::query!(
        "UPDATE OR IGNORE rejected_transfers
         SET from_txn_id = CASE WHEN from_txn_id = ?1 THEN ?2 ELSE from_txn_id END,
             to_txn_id = CASE WHEN to_txn_id = ?1 THEN ?2 ELSE to_txn_id END
         WHERE from_txn_id = ?1 OR to_txn_id = ?1",
        other,
        survivor
    )
    .execute(&mut **tx)
    .await?;
    // Nor does the history re-check flag a row the household kept.
    sqlx::query!(
        "INSERT OR IGNORE INTO recheck_keeps (transaction_id, kept_by, kept_at)
         SELECT ?, kept_by, kept_at FROM recheck_keeps WHERE transaction_id = ?",
        survivor,
        other
    )
    .execute(&mut **tx)
    .await?;
    crate::synced_rows::remove(tx, other).await?;
    sqlx::query!(
        "UPDATE transactions
         SET payee_id = CASE WHEN payee_edited = ?9 THEN coalesce(?1, payee_id)
               WHEN ?9 THEN ?1 ELSE payee_id END,
             memo = CASE WHEN memo_edited = ?7 THEN coalesce(?2, memo)
               WHEN ?7 THEN ?2 ELSE memo END,
             exclude_from_budget = max(exclude_from_budget, ?3),
             payee_edited = max(payee_edited, ?9), memo_edited = max(memo_edited, ?7),
             tags_edited = max(tags_edited, ?8),
             possible_duplicate_of = NULL,
             sync_flag = CASE
               WHEN EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = ?6)
                AND (SELECT sum(s.amount_minor) FROM transaction_splits s
                      WHERE s.transaction_id = ?6) <> amount_minor
               THEN 'amount_changed_split' END,
             updated_at = ?4, updated_by = ?5
         WHERE id = ?6",
        from.payee_id,
        from.memo,
        from.excluded,
        at,
        user_id,
        survivor,
        from.memo_edited,
        from.tags_edited,
        from.payee_edited
    )
    .execute(&mut **tx)
    .await?;
    // The transfer it took over was matched to the other row's amount.
    crate::transfers::leg_changed(tx, survivor).await?;
    Ok(())
}

/// Gives `survivor` what `other` was categorized as, when it was: its category, its split lines,
/// or the transfer it's a leg of.
async fn take_category(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    survivor: i64,
    other: i64,
) -> Result<(), Error> {
    let from = sqlx::query!(
        r#"SELECT category_id, categorized_by, categorization_reason,
             EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)
               AS "split!: bool"
           FROM transactions t WHERE id = ?"#,
        other
    )
    .fetch_one(&mut **tx)
    .await?;
    let categorized = from.category_id.is_some() || from.split;
    // A manual row that is a candidate brings its category, not the candidate.
    let from_leg = leg_of(tx, other)
        .await?
        .filter(|leg| !(leg.automatic && categorized));
    if let Some(leg) = leg_of(tx, survivor).await? {
        let decided = from.categorized_by.as_deref() == Some("user")
            || from_leg.is_some_and(|from| !from.automatic);
        if !(leg.automatic && decided) {
            return Ok(());
        }
        unpair(tx, survivor).await?;
    }
    let into = sqlx::query!(
        r#"SELECT categorized_by,
             (category_id IS NULL AND NOT EXISTS
               (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id))
               AS "bare!: bool"
           FROM transactions t WHERE id = ?"#,
        survivor
    )
    .fetch_one(&mut **tx)
    .await?;
    let into_by = into.categorized_by.as_deref();
    if from_leg.is_some_and(|leg| leg.automatic) && matches!(into_by, Some("user" | "import")) {
        return Ok(());
    }
    let keeps = match from.categorized_by.as_deref() {
        // An auto-applied category only fills a gap or replaces another auto-applied one.
        Some("history" | "rule") => {
            let replaceable =
                matches!(into_by, Some("history" | "rule")) || (into_by.is_none() && into.bare);
            !replaceable
        }
        Some("import") => into_by == Some("user"),
        // Between two set by a person, the older row's wins.
        _ => false,
    };
    if keeps {
        return Ok(());
    }
    if categorized || from_leg.is_some() {
        sqlx::query!(
            "DELETE FROM transaction_splits WHERE transaction_id = ?",
            survivor
        )
        .execute(&mut **tx)
        .await?;
        sqlx::query!(
            "UPDATE transaction_splits SET transaction_id = ? WHERE transaction_id = ?",
            survivor,
            other
        )
        .execute(&mut **tx)
        .await?;
        if from_leg.is_some() {
            sqlx::query!(
                "UPDATE transfers
                 SET from_txn_id = CASE WHEN from_txn_id = ?1 THEN ?2 ELSE from_txn_id END,
                     to_txn_id = CASE WHEN to_txn_id = ?1 THEN ?2 ELSE to_txn_id END
                 WHERE from_txn_id = ?1 OR to_txn_id = ?1",
                other,
                survivor
            )
            .execute(&mut **tx)
            .await?;
        }
        sqlx::query!(
            "UPDATE transactions
             SET category_id = ?, categorized_by = ?, categorization_reason = ?,
                 awaiting_transfer_until = NULL, needs_pipeline = 0
             WHERE id = ?",
            from.category_id,
            from.categorized_by,
            from.categorization_reason,
            survivor
        )
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

/// Points each other row flagged a possible duplicate of `other`, which a merge into `survivor`
/// deletes, at the oldest other row it could be a duplicate of; those left pointing at `other`
/// are unflagged when it goes.
async fn repoint(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    other: i64,
    survivor: i64,
) -> Result<(), Error> {
    let flagged = sqlx::query!(
        r#"SELECT id AS "id!: i64", account_id, date, amount_minor, status, raw_description
           FROM transactions
           WHERE possible_duplicate_of = ? AND id <> ? AND sync_flag = 'possible_duplicate'"#,
        other,
        survivor
    )
    .fetch_all(&mut **tx)
    .await?;
    for row in flagged {
        let candidates = sqlx::query!(
            r#"SELECT id AS "id!: i64", raw_description FROM transactions
               WHERE account_id = ? AND amount_minor = ? AND status = ?
                 AND date BETWEEN date(?, '-3 days') AND date(?, '+3 days')
                 AND id NOT IN (?, ?, ?)
                 AND sync_flag IS NOT 'possible_duplicate'
               ORDER BY date, id"#,
            row.account_id,
            row.amount_minor,
            row.status,
            row.date,
            row.date,
            row.id,
            other,
            survivor
        )
        .fetch_all(&mut **tx)
        .await?;
        if let Some(instead) = candidates
            .into_iter()
            .find(|found| similar_description(&found.raw_description, &row.raw_description))
        {
            sqlx::query!(
                "UPDATE transactions SET possible_duplicate_of = ? WHERE id = ?",
                instead.id,
                row.id
            )
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}

/// One line of a split, as the household fixes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSplitLine {
    pub category_id: i64,
    pub amount: Money,
    pub memo: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum SplitError {
    #[error("there's no such transaction")]
    NotFound,
    /// It's a transfer leg, which has no category.
    #[error("the transaction is a transfer leg")]
    TransferLeg,
    #[error("the lines don't add up to the amount")]
    DontAddUp,
    #[error("there's no such category")]
    NoSuchCategory,
    #[error(transparent)]
    Db(#[from] Error),
}

impl From<sqlx::Error> for SplitError {
    fn from(error: sqlx::Error) -> Self {
        SplitError::Db(Error::Sqlx(error))
    }
}

/// Splits row `id` into `lines`, which add up to its amount, for `author`, in place of any lines or
/// category it had; an `amount_changed_split` flag goes. A single line makes it a plain row in that
/// line's category *(agent)*, as [`crate::set_category`] would.
///
/// # Errors
/// [`SplitError::NotFound`], [`SplitError::TransferLeg`], [`SplitError::DontAddUp`],
/// [`SplitError::NoSuchCategory`], or if the database fails; nothing is written then.
pub async fn set_splits(
    pool: &SqlitePool,
    id: i64,
    lines: &[NewSplitLine],
    author: &Author<'_>,
) -> Result<(), SplitError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let found = sqlx::query!(
        r#"SELECT amount_minor,
             EXISTS (SELECT 1 FROM transfers tr WHERE tr.from_txn_id = t.id OR tr.to_txn_id = t.id)
               AS "transfer!: bool"
           FROM transactions t WHERE id = ?"#,
        id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(SplitError::NotFound)?;
    if found.transfer {
        return Err(SplitError::TransferLeg);
    }
    if !lines_add_up(
        Money::from_minor(found.amount_minor),
        lines.iter().map(|line| line.amount),
    ) {
        return Err(SplitError::DontAddUp);
    }
    for line in lines {
        if !category_exists(&mut tx, line.category_id).await? {
            return Err(SplitError::NoSuchCategory);
        }
    }
    crate::review_undo::keep(&mut tx, id, author.user_id, author.at).await?;
    sqlx::query!(
        "DELETE FROM transaction_splits WHERE transaction_id = ?",
        id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE transactions SET sync_flag = NULL
         WHERE id = ? AND sync_flag = 'amount_changed_split'",
        id
    )
    .execute(&mut *tx)
    .await?;
    if let [only] = lines {
        let decision = Decision {
            category_id: only.category_id,
            user_id: author.user_id,
            display_name: author.display_name,
            at: author.at,
        };
        assign(&mut tx, id, &decision, None).await?;
    } else {
        write_lines(&mut tx, id, lines, author).await?;
    }
    crate::rule_suggestions::refresh(&mut tx, id).await?;
    tx.commit().await?;
    Ok(())
}

/// Row `id`'s new split `lines`, and the row split by `author`.
async fn write_lines(
    tx: &mut sqlx::SqliteConnection,
    id: i64,
    lines: &[NewSplitLine],
    author: &Author<'_>,
) -> Result<(), sqlx::Error> {
    for line in lines {
        let amount = line.amount.minor();
        sqlx::query!(
            "INSERT INTO transaction_splits (transaction_id, category_id, amount_minor, memo)
             VALUES (?, ?, ?, ?)",
            id,
            line.category_id,
            amount,
            line.memo
        )
        .execute(&mut *tx)
        .await?;
    }
    let had = Had::read(tx, id).await?;
    let reason = format!("Set by {}", author.display_name);
    let at = stamp(author.at);
    sqlx::query!(
        "UPDATE transactions
         SET category_id = NULL, categorized_by = 'user', categorization_reason = ?,
             updated_at = ?, updated_by = ?
         WHERE id = ?",
        reason,
        at,
        author.user_id,
        id
    )
    .execute(&mut *tx)
    .await?;
    had.record(tx, id, None, author.user_id, &at).await
}

#[cfg(test)]
#[path = "sync_flags_edit_tests.rs"]
mod edit_tests;

#[cfg(test)]
#[path = "sync_flags_tests.rs"]
mod tests;
