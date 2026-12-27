//! The job that retrains the classifier
//! (docs/spec/m3-categorization-review.md#6-classifier-suggestions-only): nightly, and after each
//! Review session. `domain::retrain_schedule` says when; this module runs it, one at a time, and
//! records how it went. A failure leaves the stored model as it was.

use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use db::RetrainFailure;
use domain::classifier;
use domain::retrain_schedule::{self as rules, Situation, Trigger};
use jiff::Timestamp;

use crate::{ApiError, AppState};

/// The same transactions always train the same model.
const SEED: u64 = 0x5a17_ce11;

#[derive(Debug, Default)]
pub(crate) struct Retrain {
    /// Held while a retrain runs: one at a time.
    running: tokio::sync::Mutex<()>,
    /// When the schedule started, once it has.
    app_started: Mutex<Option<Timestamp>>,
}

/// Notes the app's start, which a missed night's retrain waits a few minutes from, and closes the
/// runs the last stop cut short.
pub(crate) async fn app_started(state: &AppState) -> Result<(), db::Error> {
    let now = state.now();
    *state
        .retrain
        .app_started
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(now);
    db::end_interrupted_classifier_runs(&state.pool, now).await
}

/// Retrains if it's due now. While a retrain runs this does nothing: what became due meanwhile
/// still is at the next tick.
pub(crate) async fn tick(state: &AppState) -> Result<(), ApiError> {
    let Ok(_running) = state.retrain.running.try_lock() else {
        return Ok(());
    };
    let Some(household) = db::household(&state.pool).await? else {
        return Ok(());
    };
    let tz = jiff::tz::TimeZone::get(household.timezone.name())
        .map_err(|error| ApiError::internal(&error))?;
    let app_started = state
        .retrain
        .app_started
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .unwrap_or(Timestamp::MIN);
    let (last_run, last_decision) = db::classifier_times(&state.pool).await?;
    let now = state.now();
    let situation = Situation {
        slot: rules::NIGHTLY.slot_at_or_before(now, &tz),
        app_started,
        last_run,
        last_decision,
    };
    if let Some(trigger) = rules::due(situation, now) {
        run(state, trigger).await?;
    }
    Ok(())
}

/// Retrains now and records the outcome. Only fails if that can't be recorded.
async fn run(state: &AppState, trigger: Trigger) -> Result<(), db::Error> {
    let clock = Instant::now();
    let id = db::start_classifier_run(&state.pool, trigger, state.now()).await?;
    match train_and_store(state, id).await {
        Ok((examples, stored)) => {
            let ms = clock.elapsed().as_millis();
            tracing::info!(?trigger, examples, stored, ms, "retrained the classifier");
            Ok(())
        }
        Err(failure) => {
            tracing::error!(
                ?trigger,
                code = failure.code(),
                "couldn't retrain the classifier; the old model stays"
            );
            db::fail_classifier_run(&state.pool, id, failure, state.now()).await
        }
    }
}

/// Gives how many transactions run `id` learned from, and whether that made a model.
async fn train_and_store(state: &AppState, id: i64) -> Result<(usize, bool), RetrainFailure> {
    let database = |error: db::Error| {
        tracing::error!(%error, "the classifier's retrain couldn't use the database");
        RetrainFailure::Database
    };
    let rows = db::classifier_examples(&state.pool)
        .await
        .map_err(database)?;
    let count = rows.len();
    // Seconds of pure computing on a long history: off the threads that answer requests. It can't
    // be cancelled, so stopping the app meanwhile waits for it, and Docker may cut it short.
    let model = tokio::task::spawn_blocking(move || {
        let examples: Vec<_> = rows.iter().map(db::LabelledRow::example).collect();
        classifier::train(&examples, SEED).map(|model| model.to_bytes())
    })
    .await
    .map_err(|_| RetrainFailure::Crashed)?;
    db::store_classifier(&state.pool, id, model.as_deref(), count, state.now())
        .await
        .map_err(database)?;
    Ok((count, model.is_some()))
}
