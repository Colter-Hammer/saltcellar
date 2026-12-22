//! The household's payees: listing them, and each one's review setting
//! (docs/spec/m3-categorization-review.md#3-payee-review-setting).

use domain::history_vote::ReviewMode;
use sqlx::SqlitePool;

use crate::Error;

/// A payee the household has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payee {
    pub id: i64,
    pub name: String,
    pub review_mode: ReviewMode,
}

/// Every payee, by name (ignoring case).
///
/// # Errors
/// If the database fails.
pub async fn payees(pool: &SqlitePool) -> Result<Vec<Payee>, Error> {
    sqlx::query!(
        r#"SELECT id AS "id!: i64", name, review_mode FROM payees ORDER BY name COLLATE NOCASE, id"#
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|row| {
        Ok(Payee {
            id: row.id,
            name: row.name,
            review_mode: row.review_mode.parse().map_err(|_| Error::Unreadable {
                what: "a review mode",
                value: row.review_mode.clone(),
            })?,
        })
    })
    .collect()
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
