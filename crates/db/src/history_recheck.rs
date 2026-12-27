//! The history re-check (docs/spec/m3-categorization-review.md#history-re-check): the past rows that
//! disagree with their payee's strong majority. Which those are is `domain::history_recheck`'s.
//!
//! Worked out from the rows as they are now, each time it's asked for: nothing is stored but the
//! rows a person kept (`recheck_keeps`), and nothing here changes a row *(agent)*.

use std::collections::HashSet;

use domain::history_recheck::{Row, recheck};
use domain::{Date, Money};
use sqlx::SqliteConnection;

use crate::{Error, SqlitePool};

/// A payee with likely slips.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayeeRecheck {
    pub payee_id: i64,
    pub payee: String,
    /// The category most of its rows have: the fix proposed.
    pub usual_category_id: i64,
    pub usual_rows: usize,
    /// All its categorized rows.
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
    // Undecided and Transfer-marked rows have no category. A Transfer candidate entered by hand
    // keeps its own, so legs are left out by their transfer. A split row has no one category to fix.
    let rows = sqlx::query!(
        r#"SELECT t.id AS "id!: i64", t.payee_id AS "payee_id!: i64", p.name AS payee, t.date,
             t.amount_minor, t.category_id AS "category_id!: i64",
             (c.hidden OR g.hidden) AS "hidden!: bool",
             EXISTS (SELECT 1 FROM recheck_keeps k WHERE k.transaction_id = t.id) AS "kept!: bool"
           FROM transactions t
           JOIN payees p ON p.id = t.payee_id
           JOIN categories c ON c.id = t.category_id
           JOIN category_groups g ON g.id = c.group_id
           WHERE NOT EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)
             AND NOT EXISTS (SELECT 1 FROM transfers tr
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

#[cfg(test)]
#[path = "history_recheck_tests.rs"]
mod tests;
