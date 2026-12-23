//! The payee of a new row from sync or file import
//! (docs/spec/m3-categorization-review.md#1-normalize).
//!
//! [`payee_for_new_row`] is the one call both paths make for each row they insert, so the later
//! pipeline steps (transfer detection, rules, history) have one place to join.

use domain::import::normalize as alias_of;
use domain::payees::{look_alikes, normalize};
use sqlx::SqliteConnection;

/// The payee for a new row: its text normalized, then the payee an alias of that spelling points
/// at, else a payee of that name (an existing one is reused, never replaced) with the alias
/// added. A payee made here gets its look-alikes stored, and none of them is merged.
///
/// `bank_payee` is the name the bank supplied, if any; `description` is the raw bank text.
///
/// # Errors
/// If the database fails.
pub async fn payee_for_new_row(
    tx: &mut SqliteConnection,
    description: &str,
    bank_payee: Option<&str>,
) -> Result<i64, sqlx::Error> {
    let spelling = normalize(description, bank_payee).payee;
    let alias = alias_of(&spelling);
    let known = sqlx::query_scalar!(
        r#"SELECT payee_id AS "id!: i64" FROM payee_aliases WHERE normalized_text = ?"#,
        alias
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(id) = known {
        return Ok(id);
    }
    let made = sqlx::query_scalar!(
        r#"INSERT INTO payees (name) VALUES (?) ON CONFLICT (name) DO NOTHING
           RETURNING id AS "id!: i64""#,
        spelling
    )
    .fetch_optional(&mut *tx)
    .await?;
    let id = match made {
        Some(id) => {
            store_look_alikes(tx, id, &spelling).await?;
            id
        }
        None => {
            sqlx::query_scalar!(
                r#"SELECT id AS "id!: i64" FROM payees WHERE name = ?"#,
                spelling
            )
            .fetch_one(&mut *tx)
            .await?
        }
    };
    sqlx::query!(
        "INSERT INTO payee_aliases (normalized_text, payee_id) VALUES (?, ?)
         ON CONFLICT (normalized_text) DO NOTHING",
        alias,
        id
    )
    .execute(&mut *tx)
    .await?;
    Ok(id)
}

/// The newest payee's id, to tell apart the ones an import goes on to make.
pub(crate) async fn last_payee(tx: &mut SqliteConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(r#"SELECT coalesce(max(id), 0) AS "id!: i64" FROM payees"#)
        .fetch_one(&mut *tx)
        .await
}

/// Records that batch `batch_id` made the payees added after `last`, so undoing it may delete
/// them.
pub(crate) async fn made_by_batch(
    tx: &mut SqliteConnection,
    last: i64,
    batch_id: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE payees SET created_by_batch_id = ? WHERE id > ?",
        batch_id,
        last
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// Records which other payees the new payee `id`, called `name`, resembles.
async fn store_look_alikes(
    tx: &mut SqliteConnection,
    id: i64,
    name: &str,
) -> Result<(), sqlx::Error> {
    let others = sqlx::query!(
        r#"SELECT id AS "id!: i64", name FROM payees WHERE id <> ? ORDER BY id"#,
        id
    )
    .fetch_all(&mut *tx)
    .await?;
    let similar = look_alikes(name, others.iter().map(|other| other.name.as_str()));
    for other in others.iter().filter(|o| similar.contains(&o.name.as_str())) {
        sqlx::query!(
            "INSERT INTO payee_look_alikes (payee_id, look_alike_id) VALUES (?, ?)
             ON CONFLICT DO NOTHING",
            id,
            other.id
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "new_row_payees_tests.rs"]
mod tests;
