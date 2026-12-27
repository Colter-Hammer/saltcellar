//! A person giving a transaction its category
//! (docs/spec/m3-categorization-review.md#transactions-editing-arrives): the row becomes
//! `categorized_by = 'user'`, and every change is kept in `categorization_feedback`.

use crate::{Error, SqlitePool, Suggestion, stamp};

/// Who gave the category, and when.
#[derive(Debug, Clone)]
pub struct Decision<'a> {
    pub category_id: i64,
    pub user_id: i64,
    /// The login's display name, for the reason "Set by <name>" *(agent)*.
    pub display_name: &'a str,
    pub at: jiff::Timestamp,
}

#[derive(Debug, thiserror::Error)]
pub enum CategorizeError {
    #[error("there's no such category")]
    NoSuchCategory,
    #[error("there's no such transaction")]
    NotFound,
    /// Its categories are its split lines'.
    #[error("the transaction is split")]
    Split,
    /// Transfer legs carry no category.
    #[error("the transaction is a transfer leg")]
    TransferLeg,
    #[error(transparent)]
    Db(#[from] Error),
}

impl From<sqlx::Error> for CategorizeError {
    fn from(error: sqlx::Error) -> Self {
        CategorizeError::Db(Error::Sqlx(error))
    }
}

/// Gives transaction `id` the category: `categorized_by = 'user'`, the reason "Set by <display
/// name>", and one feedback row. The category it already has changes nothing.
///
/// # Errors
/// As [`CategorizeError`]; nothing changes then.
pub async fn set_category(
    pool: &SqlitePool,
    id: i64,
    decision: &Decision<'_>,
) -> Result<(), CategorizeError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    if !category_exists(&mut tx, decision.category_id).await? {
        return Err(CategorizeError::NoSuchCategory);
    }
    let row = sqlx::query!(
        r#"SELECT
             EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)
               AS "split!: bool",
             EXISTS (SELECT 1 FROM transfers tr WHERE tr.from_txn_id = t.id OR tr.to_txn_id = t.id)
               AS "transfer!: bool"
           FROM transactions t WHERE t.id = ?"#,
        id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CategorizeError::NotFound)?;
    if row.split {
        return Err(CategorizeError::Split);
    }
    if row.transfer {
        return Err(CategorizeError::TransferLeg);
    }
    crate::review_undo::keep(&mut tx, id, decision.user_id, decision.at).await?;
    let shown = crate::review::top_suggestion(&mut tx, id).await?;
    assign(&mut tx, id, decision, shown).await?;
    crate::rule_suggestions::refresh(&mut tx, id).await?;
    tx.commit().await?;
    Ok(())
}

/// Whether there's a category `id`.
pub(crate) async fn category_exists(
    tx: &mut sqlx::SqliteConnection,
    id: i64,
) -> Result<bool, sqlx::Error> {
    let found = sqlx::query_scalar!(
        r#"SELECT id AS "id!: i64" FROM categories WHERE id = ?"#,
        id
    )
    .fetch_optional(tx)
    .await?;
    Ok(found.is_some())
}

/// Writes the decided category on row `id`, which exists and can take one, unless it has it
/// already. `shown` is the first suggestion Review had for it.
pub(crate) async fn assign(
    tx: &mut sqlx::SqliteConnection,
    id: i64,
    decision: &Decision<'_>,
    shown: Option<Suggestion>,
) -> Result<(), sqlx::Error> {
    let had = Had {
        top_suggestion_id: shown.as_ref().map(|first| first.category_id),
        top_suggestion_by: shown.map(|first| first.by.stored().to_owned()),
        ..Had::read(tx, id).await?
    };
    if had.category_id == Some(decision.category_id) {
        return Ok(());
    }
    let reason = format!("Set by {}", decision.display_name);
    let at = stamp(decision.at);
    sqlx::query!(
        "UPDATE transactions
         SET category_id = ?, categorized_by = 'user', categorization_reason = ?,
             updated_at = ?, updated_by = ?
         WHERE id = ?",
        decision.category_id,
        reason,
        at,
        decision.user_id,
        id
    )
    .execute(&mut *tx)
    .await?;
    had.record(tx, id, Some(decision.category_id), decision.user_id, &at)
        .await
}

/// A row's category before a person's change.
pub(crate) struct Had {
    category_id: Option<i64>,
    categorized_by: Option<String>,
    /// The first suggestion Review had for it, if it waited there.
    top_suggestion_id: Option<i64>,
    /// What suggested it.
    top_suggestion_by: Option<String>,
}

impl Had {
    pub(crate) async fn read(tx: &mut sqlx::SqliteConnection, id: i64) -> Result<Had, sqlx::Error> {
        sqlx::query_as!(
            Had,
            r#"SELECT category_id, categorized_by, NULL AS "top_suggestion_id: i64",
                 NULL AS "top_suggestion_by: String"
               FROM transactions WHERE id = ?"#,
            id
        )
        .fetch_one(tx)
        .await
    }

    /// Writes the feedback row for row `id` now being in `category_id`, if that's a change.
    pub(crate) async fn record(
        self,
        tx: &mut sqlx::SqliteConnection,
        id: i64,
        category_id: Option<i64>,
        user_id: i64,
        at: &str,
    ) -> Result<(), sqlx::Error> {
        if self.category_id == category_id {
            return Ok(());
        }
        sqlx::query!(
            "INSERT INTO categorization_feedback (transaction_id, previous_category_id,
                 previous_by, final_category_id, top_suggestion_id, top_suggestion_by,
                 user_id, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            id,
            self.category_id,
            self.categorized_by,
            category_id,
            self.top_suggestion_id,
            self.top_suggestion_by,
            user_id,
            at
        )
        .execute(tx)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::migrated;

    /// Row 1 auto-applied in Groceries, 2 uncategorized, 3 split, 4 a transfer leg.
    async fn ledger() -> (tempfile::TempDir, SqlitePool) {
        let (dir, pool) = migrated().await;
        sqlx::query(
            r"INSERT INTO users (id, username, display_name, password_hash)
                 VALUES (1, 'alex', 'Alex', 'x');
               INSERT INTO accounts (id, name, type, role) VALUES
                 (1, 'Checking', 'checking', 'budgeted'), (2, 'Card', 'credit_card', 'budgeted');
               INSERT INTO category_groups (id, name) VALUES (1, 'Food');
               INSERT INTO categories (id, group_id, name) VALUES (1, 1, 'Groceries'), (2, 1, 'Dining out');
               INSERT INTO transactions (id, account_id, date, amount_minor, raw_description,
                   category_id, categorized_by, categorization_reason, source, dedupe_key)
                 VALUES
                 (1, 1, '2026-01-02', -1250, 'MKT', 1, 'history', '9 of 10', 'import', 'a'),
                 (2, 1, '2026-01-02', -100, 'FEE', NULL, NULL, NULL, 'import', 'b'),
                 (3, 1, '2026-01-02', -300, 'BOTH', NULL, NULL, NULL, 'import', 'c'),
                 (4, 1, '2026-01-02', -500, 'PAY', NULL, 'transfer', NULL, 'import', 'd');
               INSERT INTO transaction_splits (transaction_id, category_id, amount_minor)
                 VALUES (3, 1, -200), (3, 2, -100);
               INSERT INTO transfers (from_account_id, to_account_id, from_txn_id, matched_by)
                 VALUES (1, 2, 4, 'import');",
        )
        .execute(&pool)
        .await
        .unwrap();
        (dir, pool)
    }

    fn decision(category_id: i64) -> Decision<'static> {
        Decision {
            category_id,
            user_id: 1,
            display_name: "Alex",
            at: "2026-03-01T12:00:00Z".parse().unwrap(),
        }
    }

    type Row = (Option<i64>, Option<String>, Option<String>, Option<i64>);

    async fn row(pool: &SqlitePool, id: i64) -> Row {
        sqlx::query_as(
            "SELECT category_id, categorized_by, categorization_reason, updated_by
             FROM transactions WHERE id = ?",
        )
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
    }

    type Feedback = (i64, Option<i64>, Option<String>, Option<i64>, Option<i64>);

    async fn feedback(pool: &SqlitePool) -> Vec<Feedback> {
        sqlx::query_as(
            "SELECT transaction_id, previous_category_id, previous_by, final_category_id, user_id
             FROM categorization_feedback ORDER BY id",
        )
        .fetch_all(pool)
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn a_change_is_the_persons_and_leaves_one_feedback_row() {
        let (_dir, pool) = ledger().await;
        set_category(&pool, 1, &decision(2)).await.unwrap();
        assert_eq!(
            row(&pool, 1).await,
            (
                Some(2),
                Some("user".to_owned()),
                Some("Set by Alex".to_owned()),
                Some(1)
            )
        );
        set_category(&pool, 2, &decision(1)).await.unwrap();
        assert_eq!(
            feedback(&pool).await,
            [
                (1, Some(1), Some("history".to_owned()), Some(2), Some(1)),
                (2, None, None, Some(1), Some(1)),
            ]
        );
    }

    #[tokio::test]
    async fn the_same_category_again_changes_nothing() {
        let (_dir, pool) = ledger().await;
        let before = row(&pool, 1).await;
        set_category(&pool, 1, &decision(1)).await.unwrap();
        assert_eq!(row(&pool, 1).await, before);
        assert_eq!(feedback(&pool).await, []);
    }

    #[tokio::test]
    async fn split_rows_transfer_legs_and_unknown_ids_are_refused() {
        let (_dir, pool) = ledger().await;
        let split = set_category(&pool, 3, &decision(1)).await;
        assert!(matches!(split, Err(CategorizeError::Split)), "{split:?}");
        let leg = set_category(&pool, 4, &decision(1)).await;
        assert!(matches!(leg, Err(CategorizeError::TransferLeg)), "{leg:?}");
        let row_99 = set_category(&pool, 99, &decision(1)).await;
        assert!(
            matches!(row_99, Err(CategorizeError::NotFound)),
            "{row_99:?}"
        );
        let category = set_category(&pool, 1, &decision(99)).await;
        assert!(
            matches!(category, Err(CategorizeError::NoSuchCategory)),
            "{category:?}"
        );
        assert_eq!(feedback(&pool).await, []);
    }

    #[tokio::test]
    async fn a_category_only_feedback_names_can_still_be_deleted() {
        let (_dir, pool) = ledger().await;
        sqlx::query("DELETE FROM transaction_splits")
            .execute(&pool)
            .await
            .unwrap();
        set_category(&pool, 2, &decision(2)).await.unwrap();
        set_category(&pool, 2, &decision(1)).await.unwrap();
        crate::delete_category(&pool, 2).await.unwrap();
        assert_eq!(
            feedback(&pool).await,
            [
                (2, None, None, None, Some(1)),
                (2, None, Some("user".to_owned()), Some(1), Some(1)),
            ]
        );
    }
}
