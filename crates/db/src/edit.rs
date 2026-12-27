//! A person editing a transaction's payee, memo, tags or exclusion from budgets
//! (docs/spec/m3-categorization-review.md#transactions-editing-arrives). The category is
//! `crate::set_category`'s. Only this row changes: another payee repoints it, and no payee is
//! renamed. What's set here stays through sync and re-imports.

use domain::manual::Details;
use domain::{Date, Money};
use sqlx::SqliteConnection;

use crate::{Error, SqlitePool, stamp};

/// Writes the details given on row `id` for login `user_id` at `now`; what's `None` stays. A value
/// the row already has changes nothing. Resolves to false when there's no such transaction.
///
/// # Errors
/// If the database fails or holds a date it can't read.
pub async fn edit_transaction(
    pool: &SqlitePool,
    id: i64,
    details: &Details,
    user_id: i64,
    now: jiff::Timestamp,
) -> Result<bool, Error> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let Some(had) = sqlx::query!(
        r#"SELECT account_id, date, amount_minor, memo, payee_id,
             exclude_from_budget AS "excluded!: bool",
             (source = 'manual' AND external_id IS NULL) AS "manual!: bool"
           FROM transactions WHERE id = ?"#,
        id
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(false);
    };
    let mut changed = false;

    if let Some(name) = &details.payee {
        let payee = match name.as_str() {
            "" => None,
            name => Some(crate::manual::payee_id(&mut tx, name).await?),
        };
        // Compared by id: a name that finds the payee the row has changes nothing.
        if payee != had.payee_id {
            sqlx::query!(
                "UPDATE transactions SET payee_id = ?, payee_edited = 1 WHERE id = ?",
                payee,
                id
            )
            .execute(&mut *tx)
            .await?;
            // A manual row has no bank text: the payee stands in for it.
            if had.manual {
                let date: Date = had.date.parse().map_err(|_| Error::Unreadable {
                    what: "a date",
                    value: had.date.clone(),
                })?;
                let key = domain::import::dedupe_key(
                    had.account_id,
                    date,
                    Money::from_minor(had.amount_minor),
                    name,
                );
                sqlx::query!(
                    "UPDATE transactions SET raw_description = ?, dedupe_key = ? WHERE id = ?",
                    name,
                    key,
                    id
                )
                .execute(&mut *tx)
                .await?;
            }
            changed = true;
        }
    }

    if let Some(memo) = &details.memo
        && memo != had.memo.as_deref().unwrap_or("")
    {
        let memo = Some(memo.as_str()).filter(|memo| !memo.is_empty());
        sqlx::query!(
            "UPDATE transactions SET memo = ?, memo_edited = 1 WHERE id = ?",
            memo,
            id
        )
        .execute(&mut *tx)
        .await?;
        changed = true;
    }

    if let Some(tags) = &details.tags
        && set_tags(&mut tx, id, tags).await?
    {
        sqlx::query!("UPDATE transactions SET tags_edited = 1 WHERE id = ?", id)
            .execute(&mut *tx)
            .await?;
        changed = true;
    }

    if let Some(excluded) = details.excluded
        && excluded != had.excluded
    {
        sqlx::query!(
            "UPDATE transactions SET exclude_from_budget = ? WHERE id = ?",
            excluded,
            id
        )
        .execute(&mut *tx)
        .await?;
        changed = true;
    }

    if changed {
        crate::rule_suggestions::recheck(&mut tx).await?;
        let at = stamp(now);
        sqlx::query!(
            "UPDATE transactions SET updated_at = ?, updated_by = ? WHERE id = ?",
            at,
            user_id,
            id
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
    }
    Ok(true)
}

/// Makes row `id`'s tags exactly `tags`; false when they already are.
pub(crate) async fn set_tags(
    tx: &mut SqliteConnection,
    id: i64,
    tags: &[String],
) -> Result<bool, sqlx::Error> {
    let mut had = sqlx::query_scalar!(
        "SELECT g.name FROM transaction_tags tt JOIN tags g ON g.id = tt.tag_id
         WHERE tt.transaction_id = ?",
        id
    )
    .fetch_all(&mut *tx)
    .await?;
    had.sort_unstable();
    let mut wanted = tags.to_vec();
    wanted.sort_unstable();
    if had == wanted {
        return Ok(false);
    }
    sqlx::query!("DELETE FROM transaction_tags WHERE transaction_id = ?", id)
        .execute(&mut *tx)
        .await?;
    for name in tags {
        sqlx::query!(
            "INSERT INTO tags (name) VALUES (?) ON CONFLICT (name) DO NOTHING",
            name
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "INSERT INTO transaction_tags (transaction_id, tag_id)
             SELECT ?, id FROM tags WHERE name = ?",
            id,
            name
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok(true)
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;
