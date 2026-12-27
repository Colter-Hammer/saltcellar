//! The Review inbox (docs/spec/m3-categorization-review.md#review): the rows of `v_review_inbox`,
//! oldest first, each with why it waits, its payee's review setting and its suggestions. The
//! suggestions are worked out when asked for, so a pick just made counts in the next row's.

use std::collections::HashMap;

use domain::history_vote::{ReviewMode, Tally};
use domain::transactions::Cursor;
use sqlx::SqliteConnection;

use crate::transactions::{Filter, TransactionRow, rows};
use crate::{Error, SqlitePool};

/// How many suggestions a row gets *(agent)*.
const SUGGESTIONS: usize = 3;

/// A category to suggest: it holds `votes` of the payee's `of` history votes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub category_id: i64,
    pub category: String,
    pub votes: usize,
    pub of: usize,
}

/// A transaction waiting in Review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewItem {
    pub row: TransactionRow,
    pub payee_id: Option<i64>,
    /// The payee's; `None` without one.
    pub review_mode: Option<ReviewMode>,
    /// Why the pipeline left it; `None` for a row from before the pipeline.
    pub reason: Option<String>,
    /// Best first; empty when the payee has no history. Hidden categories aren't suggested, but
    /// their votes still count in `of`.
    pub suggestions: Vec<Suggestion>,
}

/// One page of the inbox, and where the next one starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewPage {
    pub items: Vec<ReviewItem>,
    pub next: Option<Cursor>,
}

/// How many transactions wait in Review.
///
/// # Errors
/// If the database fails.
pub async fn review_count(pool: &SqlitePool) -> Result<i64, Error> {
    Ok(
        sqlx::query_scalar!(r#"SELECT count(*) AS "count!: i64" FROM v_review_inbox"#)
            .fetch_one(pool)
            .await?,
    )
}

/// Up to `limit` of the transactions waiting in Review, oldest first by date then id, starting
/// after `after` (or from the oldest).
///
/// # Errors
/// If the database fails, or holds a value it can't read.
pub async fn review_inbox(
    pool: &SqlitePool,
    after: Option<Cursor>,
    limit: u32,
) -> Result<ReviewPage, Error> {
    let after_date = after.map(|cursor| cursor.date.to_string());
    let after_id = after.map(|cursor| cursor.id);
    // One more than asked, to know whether there's another page.
    let fetched = i64::from(limit) + 1;
    let mut found = sqlx::query!(
        r#"SELECT r.id AS "id!: i64", r.payee_id, r.categorization_reason,
             p.review_mode AS "review_mode?"
           FROM v_review_inbox r LEFT JOIN payees p ON p.id = r.payee_id
           WHERE ?1 IS NULL OR r.date > ?1 OR (r.date = ?1 AND r.id > ?2)
           ORDER BY r.date, r.id
           LIMIT ?3"#,
        after_date,
        after_id,
        fetched
    )
    .fetch_all(pool)
    .await?;
    let more = found.len() > limit as usize;
    found.truncate(limit as usize);

    let mut items = Vec::with_capacity(found.len());
    // A waiting row has no vote, so all of a payee's get the same suggestions.
    let mut by_payee: HashMap<i64, Vec<Suggestion>> = HashMap::new();
    for waiting in found {
        // Gone since the query above: it isn't waiting any more.
        let Some(row) = rows(pool, Some(waiting.id), &Filter::default(), None, 1)
            .await?
            .pop()
        else {
            continue;
        };
        let suggestions = match waiting.payee_id {
            None => Vec::new(),
            Some(payee) => {
                if let Some(known) = by_payee.get(&payee) {
                    known.clone()
                } else {
                    let found = suggestions(&mut *pool.acquire().await?, payee, waiting.id).await?;
                    by_payee.insert(payee, found.clone());
                    found
                }
            }
        };
        items.push(ReviewItem {
            suggestions,
            row,
            payee_id: waiting.payee_id,
            review_mode: waiting
                .review_mode
                .map(|mode| crate::pipeline::review_mode(&mode))
                .transpose()?,
            reason: waiting.categorization_reason,
        });
    }
    let next = items.last().filter(|_| more).map(|last| Cursor {
        date: last.row.date,
        id: last.row.id,
    });
    Ok(ReviewPage { items, next })
}

/// The first suggestion Review has for row `id` now; `None` if it isn't waiting there or has none.
pub(crate) async fn top_suggestion(
    tx: &mut SqliteConnection,
    id: i64,
) -> Result<Option<i64>, Error> {
    let payee = sqlx::query_scalar!("SELECT payee_id FROM v_review_inbox WHERE id = ?", id)
        .fetch_optional(&mut *tx)
        .await?
        .flatten();
    let Some(payee) = payee else { return Ok(None) };
    let suggestions = suggestions(tx, payee, id).await?;
    Ok(suggestions.first().map(|first| first.category_id))
}

/// The payee's history picks for row `id`, over its other rows as they are now.
async fn suggestions(
    conn: &mut SqliteConnection,
    payee: i64,
    id: i64,
) -> Result<Vec<Suggestion>, Error> {
    let tally = Tally::of(&crate::pipeline::past(conn, payee, id).await?);
    let of = tally.votes();
    let mut suggestions = Vec::new();
    for count in &tally.ranked {
        if suggestions.len() == SUGGESTIONS {
            break;
        }
        let shown = sqlx::query_scalar!(
            "SELECT c.name FROM categories c JOIN category_groups g ON g.id = c.group_id
             WHERE c.id = ? AND NOT c.hidden AND NOT g.hidden",
            count.category
        )
        .fetch_optional(&mut *conn)
        .await?;
        if let Some(category) = shown {
            suggestions.push(Suggestion {
                category_id: count.category,
                category,
                votes: count.votes,
                of,
            });
        }
    }
    Ok(suggestions)
}

#[cfg(test)]
#[path = "review_tests.rs"]
mod tests;
