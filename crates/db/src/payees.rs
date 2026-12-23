//! The household's payees: listing them, each one's review setting and aliases, and merging two
//! (docs/spec/m3-categorization-review.md#rules--payees).

use std::cmp::Reverse;
use std::collections::HashMap;

use domain::history_vote::ReviewMode;
use domain::import::normalize as alias_of;
use domain::payees::normalize;
use sqlx::{SqliteConnection, SqlitePool};

use crate::Error;

/// A payee the household has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payee {
    pub id: i64,
    pub name: String,
    pub review_mode: ReviewMode,
    /// The older payees this one looks like, the closest first (most leading words shared,
    /// then oldest), offered for merging and never merged by itself.
    pub look_alikes: Vec<i64>,
}

/// Every payee, by name (ignoring case).
///
/// # Errors
/// If the database fails.
pub async fn payees(pool: &SqlitePool) -> Result<Vec<Payee>, Error> {
    // One read transaction, so the pairs match the payees.
    let mut tx = pool.begin().await?;
    let pairs = sqlx::query!(
        r#"SELECT payee_id AS "payee!: i64", look_alike_id AS "other!: i64"
           FROM payee_look_alikes ORDER BY look_alike_id"#
    )
    .fetch_all(&mut *tx)
    .await?;
    let mut look_alikes: HashMap<i64, Vec<i64>> = HashMap::new();
    for pair in pairs {
        look_alikes.entry(pair.payee).or_default().push(pair.other);
    }
    let rows = sqlx::query!(
        r#"SELECT id AS "id!: i64", name, review_mode FROM payees ORDER BY name COLLATE NOCASE, id"#
    )
    .fetch_all(&mut *tx)
    .await?;
    let names: HashMap<i64, String> = rows
        .iter()
        .map(|row| (row.id, alias_of(&row.name)))
        .collect();
    for (id, others) in &mut look_alikes {
        let name = names.get(id).map_or("", String::as_str);
        // Stable, so equally close ones stay oldest first.
        others.sort_by_key(|other| {
            Reverse(shared_words(
                name,
                names.get(other).map_or("", String::as_str),
            ))
        });
    }
    rows.into_iter()
        .map(|row| {
            Ok(Payee {
                id: row.id,
                name: row.name,
                review_mode: row.review_mode.parse().map_err(|_| Error::Unreadable {
                    what: "a review mode",
                    value: row.review_mode.clone(),
                })?,
                look_alikes: look_alikes.remove(&row.id).unwrap_or_default(),
            })
        })
        .collect()
}

/// How many words two spellings start with in common.
fn shared_words(a: &str, b: &str) -> usize {
    a.split(' ')
        .zip(b.split(' '))
        .take_while(|(a, b)| a == b)
        .count()
}

/// Sets a payee's review mode; false if there's no payee `id`.
///
/// # Errors
/// If the database fails.
pub async fn set_review_mode(pool: &SqlitePool, id: i64, mode: ReviewMode) -> Result<bool, Error> {
    let mode = mode.as_str();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let done = sqlx::query!("UPDATE payees SET review_mode = ? WHERE id = ?", mode, id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(done.rows_affected() > 0)
}

/// Why a payee couldn't be merged or given an alias.
#[derive(Debug, thiserror::Error)]
pub enum PayeeError {
    #[error("no such payee")]
    NotFound,
    #[error("no such payee to keep")]
    NoSuchKept,
    #[error("a payee can't be merged into itself")]
    SamePayee,
    #[error("the spelling has no letters or digits")]
    BlankSpelling,
    /// The spelling is already another payee's alias: its name.
    #[error("the spelling belongs to another payee")]
    Taken(String),
    #[error(transparent)]
    Database(#[from] Error),
}

impl From<sqlx::Error> for PayeeError {
    fn from(error: sqlx::Error) -> Self {
        PayeeError::Database(error.into())
    }
}

/// The payee called exactly `name`, else the one that has its spelling as an alias.
pub(crate) async fn payee_by_name(
    tx: &mut SqliteConnection,
    name: &str,
) -> Result<Option<i64>, sqlx::Error> {
    let alias = alias_of(name);
    sqlx::query_scalar!(
        r#"SELECT id AS "id!: i64" FROM (
             SELECT id, 0 AS rank FROM payees WHERE name = ?1
             UNION ALL
             SELECT payee_id, 1 FROM payee_aliases WHERE normalized_text = ?2
           ) ORDER BY rank LIMIT 1"#,
        name,
        alias
    )
    .fetch_optional(&mut *tx)
    .await
}

/// Merges payee `from` into payee `into`, which keeps its name and review setting: every row,
/// alias and record that pointed at `from` points at `into`, `from`'s name becomes one of its
/// aliases, and `from` is deleted. Resolves to the number of transactions moved.
///
/// # Errors
/// [`PayeeError::NotFound`], [`PayeeError::NoSuchKept`], [`PayeeError::SamePayee`], or if the
/// database fails; nothing is changed then.
pub async fn merge_payees(pool: &SqlitePool, from: i64, into: i64) -> Result<u64, PayeeError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let name = sqlx::query_scalar!("SELECT name FROM payees WHERE id = ?", from)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(PayeeError::NotFound)?;
    if from == into {
        return Err(PayeeError::SamePayee);
    }
    sqlx::query_scalar!("SELECT name FROM payees WHERE id = ?", into)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(PayeeError::NoSuchKept)?;

    let moved = sqlx::query!(
        "UPDATE transactions SET payee_id = ? WHERE payee_id = ?",
        into,
        from
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    // Restoring a dropped row and undoing an import both bring a stored payee id back.
    sqlx::query!(
        "UPDATE dropped_transactions
         SET snapshot = json_set(snapshot, '$.transaction.payee_id', ?1)
         WHERE snapshot ->> '$.transaction.payee_id' = ?2",
        into,
        from
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE import_batch_rows SET prior_fields = json_set(prior_fields, '$.payee_id', ?1)
         WHERE prior_fields ->> '$.payee_id' = ?2",
        into,
        from
    )
    .execute(&mut *tx)
    .await?;

    sqlx::query!(
        "UPDATE payee_aliases SET payee_id = ? WHERE payee_id = ?",
        into,
        from
    )
    .execute(&mut *tx)
    .await?;
    let alias = alias_of(&name);
    if !alias.is_empty() {
        sqlx::query!(
            "INSERT INTO payee_aliases (normalized_text, payee_id) VALUES (?, ?)
             ON CONFLICT (normalized_text) DO UPDATE SET payee_id = excluded.payee_id",
            alias,
            into
        )
        .execute(&mut *tx)
        .await?;
    }

    // A newer payee that looked like the merged one now looks like the kept one. The merged
    // payee's own pairs, and any left over, go with it (ON DELETE CASCADE).
    sqlx::query!(
        "INSERT INTO payee_look_alikes (payee_id, look_alike_id)
         SELECT payee_id, ?1 FROM payee_look_alikes WHERE look_alike_id = ?2 AND payee_id <> ?1
         ON CONFLICT DO NOTHING",
        into,
        from
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!("DELETE FROM payees WHERE id = ?", from)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(moved)
}

/// Payee `id`'s aliases, in order.
///
/// # Errors
/// [`PayeeError::NotFound`], or if the database fails.
pub async fn payee_aliases(pool: &SqlitePool, id: i64) -> Result<Vec<String>, PayeeError> {
    let mut tx = pool.begin().await?;
    check_payee(&mut tx, id).await?;
    Ok(sqlx::query_scalar!(
        r#"SELECT normalized_text AS "text!" FROM payee_aliases WHERE payee_id = ?
           ORDER BY normalized_text"#,
        id
    )
    .fetch_all(&mut *tx)
    .await?)
}

/// Gives payee `id` the alias for bank text `text`, stored as new rows would spell it
/// ([`payee_for_new_row`](crate::payee_for_new_row)). One it has already is left as it is.
///
/// # Errors
/// [`PayeeError::NotFound`], [`PayeeError::BlankSpelling`], [`PayeeError::Taken`], or if the
/// database fails.
pub async fn add_payee_alias(pool: &SqlitePool, id: i64, text: &str) -> Result<(), PayeeError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    check_payee(&mut tx, id).await?;
    if alias_of(text).is_empty() {
        return Err(PayeeError::BlankSpelling);
    }
    let alias = alias_of(&normalize(text, None).payee);
    let owner = sqlx::query!(
        r#"SELECT p.id AS "id!: i64", p.name FROM payee_aliases a
           JOIN payees p ON p.id = a.payee_id WHERE a.normalized_text = ?"#,
        alias
    )
    .fetch_optional(&mut *tx)
    .await?;
    match owner {
        Some(owner) if owner.id != id => return Err(PayeeError::Taken(owner.name)),
        Some(_) => {}
        None => {
            sqlx::query!(
                "INSERT INTO payee_aliases (normalized_text, payee_id) VALUES (?, ?)",
                alias,
                id
            )
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

/// Takes the alias `spelling` from payee `id`; false if it didn't have it.
///
/// # Errors
/// If the database fails.
pub async fn remove_payee_alias(pool: &SqlitePool, id: i64, spelling: &str) -> Result<bool, Error> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let done = sqlx::query!(
        "DELETE FROM payee_aliases WHERE payee_id = ? AND normalized_text = ?",
        id,
        spelling
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(done.rows_affected() > 0)
}

async fn check_payee(tx: &mut SqliteConnection, id: i64) -> Result<(), PayeeError> {
    sqlx::query_scalar!("SELECT name FROM payees WHERE id = ?", id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(PayeeError::NotFound)?;
    Ok(())
}

#[cfg(test)]
#[path = "payees_tests.rs"]
mod tests;
