//! What the classifier's retrain reads and keeps
//! (docs/spec/m3-categorization-review.md#6-classifier-suggestions-only): the transactions to learn
//! from, the one stored model, and a record of each run.

use domain::Money;
use domain::classifier::{Example, Model, Row};
use domain::retrain_schedule::Trigger;
use jiff::{SignedDuration, Timestamp};
use sqlx::SqliteConnection;

use crate::{Error, SqlitePool, parse_stamp, stamp};

/// How long runs are recorded, as sync runs are *(agent)*.
const RUNS_KEPT: SignedDuration = domain::sync_schedule::RUNS_KEPT;

/// A transaction to learn from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelledRow {
    payee: String,
    description: String,
    amount: Money,
    category: i64,
}

impl LabelledRow {
    /// The row as the classifier reads it.
    #[must_use]
    pub fn example(&self) -> Example<'_> {
        Example {
            row: Row {
                payee: &self.payee,
                description: &self.description,
                amount: self.amount,
            },
            category: self.category,
        }
    }
}

/// Why a retrain failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetrainFailure {
    /// The database didn't answer or refused the model.
    Database,
    /// Training panicked.
    Crashed,
}

impl RetrainFailure {
    /// As recorded in `classifier_runs.error_code`.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            RetrainFailure::Database => "database",
            RetrainFailure::Crashed => "crashed",
        }
    }
}

/// The transactions with one category the classifier may suggest, in a fixed order: no splits, no
/// transfer legs (candidates included), nothing in a hidden category or group.
///
/// # Errors
/// If the database fails.
pub async fn classifier_examples(pool: &SqlitePool) -> Result<Vec<LabelledRow>, Error> {
    let rows = sqlx::query!(
        r#"SELECT coalesce(p.name, '') AS "payee!: String", t.raw_description, t.amount_minor,
             c.id AS "category!: i64"
           FROM transactions t
           JOIN categories c ON c.id = t.category_id AND NOT c.hidden
           JOIN category_groups g ON g.id = c.group_id AND NOT g.hidden
           LEFT JOIN payees p ON p.id = t.payee_id
           WHERE NOT EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)
             AND NOT EXISTS (SELECT 1 FROM transfers x WHERE x.from_txn_id = t.id OR x.to_txn_id = t.id)
           ORDER BY t.id"#
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| LabelledRow {
            payee: row.payee,
            description: row.raw_description,
            amount: Money::from_minor(row.amount_minor),
            category: row.category,
        })
        .collect())
}

/// Records that a retrain started at `at`, and forgets old runs. Gives the run's id.
///
/// # Errors
/// If the database fails.
pub async fn start_classifier_run(
    pool: &SqlitePool,
    trigger: Trigger,
    at: Timestamp,
) -> Result<i64, Error> {
    let trigger = match trigger {
        Trigger::Nightly => "nightly",
        Trigger::Review => "review",
    };
    let (started, old) = (stamp(at), stamp(at - RUNS_KEPT));
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query!("DELETE FROM classifier_runs WHERE started_at < ?", old)
        .execute(&mut *tx)
        .await?;
    let id = sqlx::query!(
        "INSERT INTO classifier_runs (trigger, started_at) VALUES (?, ?)",
        trigger,
        started
    )
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    tx.commit().await?;
    Ok(id)
}

/// Stores what run `id` trained from `examples` transactions in place of the old model, and records
/// that it worked, together. `None`, for too little to learn from, leaves no model.
///
/// # Errors
/// If the database fails; the old model stays then.
pub async fn store_classifier(
    pool: &SqlitePool,
    id: i64,
    model: Option<&[u8]>,
    examples: usize,
    at: Timestamp,
) -> Result<(), Error> {
    let at = stamp(at);
    let examples = i64::try_from(examples).unwrap_or(i64::MAX);
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    if let Some(model) = model {
        sqlx::query!(
            "INSERT INTO classifier_model (id, model, trained_at) VALUES (1, ?, ?)
             ON CONFLICT (id) DO UPDATE SET model = excluded.model, trained_at = excluded.trained_at",
            model,
            at
        )
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query!("DELETE FROM classifier_model")
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query!(
        "UPDATE classifier_runs SET finished_at = ?, examples = ? WHERE id = ?",
        at,
        examples,
        id
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Records that run `id` failed.
///
/// # Errors
/// If the database fails.
pub async fn fail_classifier_run(
    pool: &SqlitePool,
    id: i64,
    failure: RetrainFailure,
    at: Timestamp,
) -> Result<(), Error> {
    let (at, code) = (stamp(at), failure.code());
    sqlx::query!(
        "UPDATE classifier_runs SET finished_at = ?, error_code = ? WHERE id = ?",
        at,
        code,
        id
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Records runs the app stopped in the middle of as interrupted. Only for a start, before anything
/// retrains.
///
/// # Errors
/// If the database fails.
pub async fn end_interrupted_classifier_runs(
    pool: &SqlitePool,
    at: Timestamp,
) -> Result<(), Error> {
    let at = stamp(at);
    sqlx::query!(
        "UPDATE classifier_runs SET finished_at = ?, error_code = 'interrupted'
         WHERE finished_at IS NULL",
        at
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// When the last retrain started, and when someone last decided a transaction that waited in
/// Review (one taken back since doesn't count).
///
/// A run the app stopped in the middle of doesn't count, so it's done again; but the second in a
/// row does, so that training that brings the app down can't do so at every start.
///
/// # Errors
/// If the database fails or holds a time it can't read.
pub async fn classifier_times(
    pool: &SqlitePool,
) -> Result<(Option<Timestamp>, Option<Timestamp>), Error> {
    let newest = sqlx::query!(
        r#"SELECT started_at, error_code IS 'interrupted' AS "interrupted!: bool"
           FROM classifier_runs ORDER BY id DESC LIMIT 2"#
    )
    .fetch_all(pool)
    .await?;
    let last_run = match &newest[..] {
        [cut_short, before] if cut_short.interrupted && !before.interrupted => Some(before),
        [cut_short] if cut_short.interrupted => None,
        runs => runs.first(),
    };
    let last_decision =
        sqlx::query_scalar!(r#"SELECT max(decided_at) AS "at: String" FROM review_undos"#)
            .fetch_one(pool)
            .await?;
    Ok((
        last_run
            .map(|run| parse_stamp(run.started_at.clone()))
            .transpose()?,
        last_decision.map(parse_stamp).transpose()?,
    ))
}

/// The stored model's bytes, for `domain::classifier::Model::from_bytes`.
///
/// # Errors
/// If the database fails.
pub async fn classifier_model(pool: &SqlitePool) -> Result<Option<Vec<u8>>, Error> {
    stored(&mut *pool.acquire().await?).await
}

async fn stored(conn: &mut SqliteConnection) -> Result<Option<Vec<u8>>, Error> {
    Ok(
        sqlx::query_scalar!("SELECT model FROM classifier_model WHERE id = 1")
            .fetch_optional(conn)
            .await?,
    )
}

/// The stored model, ready to use. `None` when there's none, or it's from another version of the
/// app or damaged: the next retrain replaces it.
pub(crate) async fn model(conn: &mut SqliteConnection) -> Result<Option<Model>, Error> {
    Ok(stored(conn)
        .await?
        .and_then(|bytes| Model::from_bytes(&bytes).ok()))
}

#[cfg(test)]
#[path = "classifier_tests.rs"]
mod tests;
