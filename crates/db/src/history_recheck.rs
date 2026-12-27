//! The history re-check (docs/spec/m3-categorization-review.md#history-re-check): the past rows that
//! disagree with their payee's strong majority. Which those are is `domain::history_recheck`'s.
//!
//! Worked out from the rows as they are now, each time it's asked for: nothing is stored but the
//! rows a person kept (`recheck_keeps`) *(agent)*. A row changes only when a person fixes it.

use std::collections::{BTreeSet, HashMap, HashSet};

use domain::history_recheck::{Row, recheck};
use domain::{Date, Money};
use sqlx::SqliteConnection;

use crate::categorize::{Decision, assign};
use crate::{Error, SqlitePool, stamp};

/// A payee with likely slips.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayeeRecheck {
    pub payee_id: i64,
    pub payee: String,
    /// The category most of its rows have: the fix proposed.
    pub usual_category_id: i64,
    pub usual_rows: usize,
    /// All its categorized rows, those a person kept included.
    pub categorized_rows: usize,
    /// Newest first; never empty.
    pub flagged: Vec<FlaggedRow>,
}

/// A row that's likely in the wrong category.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlaggedRow {
    pub id: i64,
    pub date: Date,
    pub amount: Money,
    /// The category it has now.
    pub category_id: i64,
}

/// Re-checks the whole history: the payees with likely slips, the most slips first, then by name
/// *(agent)*.
///
/// # Errors
/// If the database fails or holds a date the app can't read.
pub async fn history_recheck(pool: &SqlitePool) -> Result<Vec<PayeeRecheck>, Error> {
    run(&mut *pool.acquire().await?).await
}

/// [`history_recheck`], inside a transaction.
///
/// # Errors
/// As [`history_recheck`].
pub(crate) async fn run(conn: &mut SqliteConnection) -> Result<Vec<PayeeRecheck>, Error> {
    // Undecided, Transfer-marked and split rows have no category of their own. A Transfer candidate
    // entered by hand keeps its, so legs are left out by their transfer.
    let rows = sqlx::query!(
        r#"SELECT t.id AS "id!: i64", t.payee_id AS "payee_id!: i64", p.name AS payee, t.date,
             t.amount_minor, t.category_id AS "category_id!: i64",
             (c.hidden OR g.hidden) AS "hidden!: bool",
             EXISTS (SELECT 1 FROM recheck_keeps k WHERE k.transaction_id = t.id) AS "kept!: bool"
           FROM transactions t
           JOIN payees p ON p.id = t.payee_id
           JOIN categories c ON c.id = t.category_id
           JOIN category_groups g ON g.id = c.group_id
           WHERE NOT EXISTS (SELECT 1 FROM transfers tr
                             WHERE tr.from_txn_id = t.id OR tr.to_txn_id = t.id)
           ORDER BY t.payee_id, t.date, t.id"#
    )
    .fetch_all(conn)
    .await?;
    let mut payees = Vec::new();
    for rows in rows.chunk_by(|a, b| a.payee_id == b.payee_id) {
        let history: Vec<Row> = rows
            .iter()
            .map(|row| Row {
                id: row.id,
                category: row.category_id,
                kept: row.kept,
            })
            .collect();
        let Some(found) = recheck(&history) else {
            continue;
        };
        let Some(usual) = rows.iter().find(|row| row.category_id == found.usual) else {
            continue;
        };
        // As in the history vote, a hidden category counts but is never proposed.
        if usual.hidden {
            continue;
        }
        let ids: HashSet<i64> = found.flagged.into_iter().collect();
        let flagged = rows
            .iter()
            .rev()
            .filter(|row| ids.contains(&row.id))
            .map(|row| {
                Ok(FlaggedRow {
                    id: row.id,
                    date: row.date.parse().map_err(|_| Error::Unreadable {
                        what: "a date",
                        value: row.date.clone(),
                    })?,
                    amount: Money::from_minor(row.amount_minor),
                    category_id: row.category_id,
                })
            })
            .collect::<Result<_, Error>>()?;
        payees.push(PayeeRecheck {
            payee_id: usual.payee_id,
            payee: usual.payee.clone(),
            usual_category_id: found.usual,
            usual_rows: found.usual_rows,
            categorized_rows: found.rows,
            flagged,
        });
    }
    payees.sort_by_cached_key(|found| {
        (
            std::cmp::Reverse(found.flagged.len()),
            found.payee.to_lowercase(),
            found.payee_id,
        )
    });
    Ok(payees)
}

/// A flagged row as a person saw it, when they decided on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeenSlip {
    pub id: i64,
    pub category_id: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum RecheckError {
    /// One of the rows isn't a likely slip anymore, or not from the category or to the one seen.
    #[error("the history changed since it was re-checked")]
    Changed,
    #[error(transparent)]
    Db(#[from] Error),
}

impl From<sqlx::Error> for RecheckError {
    fn from(error: sqlx::Error) -> Self {
        RecheckError::Db(Error::Sqlx(error))
    }
}

/// Gives the slips `seen` their payee's usual category, which the decision names, as
/// [`crate::set_category`] would: each is a correction, so rules may be suggested.
///
/// # Errors
/// [`RecheckError::Changed`] if the re-check wouldn't propose just that for each of them now;
/// nothing changes then, nor if the database fails.
pub async fn fix_slips(
    pool: &SqlitePool,
    seen: &[SeenSlip],
    decision: &Decision<'_>,
) -> Result<(), RecheckError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let proposed = still_flagged(&mut tx, seen).await?;
    if proposed
        .iter()
        .any(|slip| slip.usual_category_id != decision.category_id)
    {
        return Err(RecheckError::Changed);
    }
    for slip in seen {
        assign(&mut tx, slip.id, decision, None).await?;
    }
    suggest(&mut tx, &proposed).await?;
    tx.commit().await?;
    Ok(())
}

/// Keeps the slips `seen` in the category they have, for login `user_id` at `now`: they're never
/// flagged again. Ones that differ from the payee's others by a condition may suggest a rule.
///
/// # Errors
/// [`RecheckError::Changed`] if one isn't flagged in that category now; nothing is kept then, nor
/// if the database fails.
pub async fn keep_slips(
    pool: &SqlitePool,
    seen: &[SeenSlip],
    user_id: i64,
    now: jiff::Timestamp,
) -> Result<(), RecheckError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let proposed = still_flagged(&mut tx, seen).await?;
    let at = stamp(now);
    for slip in seen {
        sqlx::query!(
            "INSERT INTO recheck_keeps (transaction_id, kept_by, kept_at) VALUES (?, ?, ?)
             ON CONFLICT (transaction_id) DO NOTHING",
            slip.id,
            user_id,
            at
        )
        .execute(&mut *tx)
        .await?;
    }
    suggest(&mut tx, &proposed).await?;
    tx.commit().await?;
    Ok(())
}

/// Works out the rule suggestions again for the payees of the slips decided.
async fn suggest(tx: &mut SqliteConnection, decided: &[Proposed]) -> Result<(), Error> {
    let payees: BTreeSet<i64> = decided.iter().map(|slip| slip.payee_id).collect();
    for payee in payees {
        crate::rule_suggestions::refresh_payee(tx, payee).await?;
    }
    Ok(())
}

/// What's proposed for a slip.
struct Proposed {
    payee_id: i64,
    usual_category_id: i64,
}

/// What the re-check proposes for each of `seen` now, if it still flags them all as seen.
async fn still_flagged(
    tx: &mut SqliteConnection,
    seen: &[SeenSlip],
) -> Result<Vec<Proposed>, RecheckError> {
    let payees = run(tx).await?;
    let now: HashMap<i64, (i64, &PayeeRecheck)> = payees
        .iter()
        .flat_map(|payee| {
            let rows = payee.flagged.iter();
            rows.map(move |row| (row.id, (row.category_id, payee)))
        })
        .collect();
    seen.iter()
        .map(|slip| match now.get(&slip.id) {
            Some((category, payee)) if *category == slip.category_id => Ok(Proposed {
                payee_id: payee.payee_id,
                usual_category_id: payee.usual_category_id,
            }),
            _ => Err(RecheckError::Changed),
        })
        .collect()
}

#[cfg(test)]
#[path = "history_recheck_tests.rs"]
mod tests;
