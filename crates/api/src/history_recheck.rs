//! The history re-check (docs/spec/m3-categorization-review.md#history-re-check): the past
//! transactions whose category disagrees with their payee's strong majority. Reading it changes
//! nothing; a person fixes or keeps each.

use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::error::{Body, ErrorEnvelope};
use crate::session::Current;
use crate::{ApiError, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/history-recheck", get(list))
        .route("/history-recheck/fix", post(fix))
        .route("/history-recheck/keep", post(keep))
}

/// What the re-check found.
#[derive(Serialize, ToSchema)]
pub struct HistoryRecheck {
    /// The payees with likely slips, the most slips first; empty when there's nothing to fix.
    payees: Vec<RecheckPayee>,
}

/// "Usually Gas (47 of 49)", and the transactions that aren't.
#[derive(Serialize, ToSchema)]
pub struct RecheckPayee {
    payee_id: i64,
    payee: String,
    /// The category most of its transactions have: the fix proposed.
    usual_category_id: i64,
    usual_rows: u64,
    /// All its categorized transactions, whichever category each is in, those the household kept
    /// included. So `categorized_rows - usual_rows` can be more than are `flagged`: the rest were
    /// kept, or are a recent switch. Split ones and transfers don't count.
    categorized_rows: u64,
    /// The likely slips, newest first; never empty.
    flagged: Vec<RecheckRow>,
}

/// A transaction that's likely in the wrong category.
#[derive(Serialize, ToSchema)]
pub struct RecheckRow {
    /// The transaction's id.
    id: i64,
    /// `YYYY-MM-DD`.
    date: String,
    /// In minor units: negative is money out.
    amount_minor: i64,
    /// The category it has now.
    category_id: i64,
}

/// `GET /api/v1/history-recheck`: re-checks the whole history as it is now. Nothing changes; a
/// transaction the household kept is never listed again.
#[utoipa::path(
    get,
    path = "/api/v1/history-recheck",
    operation_id = "getHistoryRecheck",
    responses(
        (status = 200, description = "The payees with likely slips.", body = HistoryRecheck),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
    ),
)]
pub async fn list(State(state): State<AppState>) -> Result<Json<HistoryRecheck>, ApiError> {
    let payees = db::history_recheck(&state.pool).await?;
    Ok(Json(HistoryRecheck {
        payees: payees
            .into_iter()
            .map(|found| RecheckPayee {
                payee_id: found.payee_id,
                payee: found.payee,
                usual_category_id: found.usual_category_id,
                usual_rows: found.usual_rows as u64,
                categorized_rows: found.categorized_rows as u64,
                flagged: found
                    .flagged
                    .into_iter()
                    .map(|row| RecheckRow {
                        id: row.id,
                        date: row.date.to_string(),
                        amount_minor: row.amount.minor(),
                        category_id: row.category_id,
                    })
                    .collect(),
            })
            .collect(),
    }))
}

/// A flagged transaction, as `GET /api/v1/history-recheck` listed it.
#[derive(Deserialize, ToSchema)]
pub struct SeenSlip {
    /// The transaction's id.
    id: i64,
    /// The category it was listed with.
    category_id: i64,
}

/// The transactions to move to their payee's usual category.
#[derive(Deserialize, ToSchema)]
pub struct FixSlips {
    /// The `usual_category_id` proposed.
    category_id: i64,
    rows: Vec<SeenSlip>,
}

/// The transactions whose category is right as it is.
#[derive(Deserialize, ToSchema)]
pub struct KeepSlips {
    rows: Vec<SeenSlip>,
}

fn seen(rows: Vec<SeenSlip>) -> Vec<db::SeenSlip> {
    rows.into_iter()
        .map(|SeenSlip { id, category_id }| db::SeenSlip { id, category_id })
        .collect()
}

fn refused(error: db::RecheckError) -> ApiError {
    match error {
        db::RecheckError::Changed => ApiError::new(
            StatusCode::CONFLICT,
            "recheck_changed",
            "The history changed since this was listed. Nothing was changed; look again.",
        ),
        db::RecheckError::Db(error) => error.into(),
    }
}

/// `POST /api/v1/history-recheck/fix`: gives flagged transactions their payee's usual category, all
/// or none. Each records `categorized_by = 'user'`, the reason "Set by <display name>" and a
/// feedback row, and may bring a rule suggestion.
#[utoipa::path(
    post,
    path = "/api/v1/history-recheck/fix",
    operation_id = "fixHistoryRecheck",
    request_body = FixSlips,
    responses(
        (status = 204, description = "They have the category."),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 409, description = "`recheck_changed`: one isn't flagged anymore, or its category or the one proposed changed. Nothing was changed.", body = ErrorEnvelope),
    ),
)]
pub async fn fix(
    State(state): State<AppState>,
    Extension(current): Extension<Current>,
    Body(body): Body<FixSlips>,
) -> Result<StatusCode, ApiError> {
    let decision = db::Decision {
        category_id: body.category_id,
        user_id: current.login.user_id,
        display_name: &current.login.display_name,
        at: state.now(),
    };
    db::fix_slips(&state.pool, &seen(body.rows), &decision)
        .await
        .map_err(refused)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/v1/history-recheck/keep`: keeps flagged transactions in the category they have, all or
/// none. They're never flagged again, and applying a rule to past transactions leaves their
/// category.
#[utoipa::path(
    post,
    path = "/api/v1/history-recheck/keep",
    operation_id = "keepHistoryRecheck",
    request_body = KeepSlips,
    responses(
        (status = 204, description = "They're kept."),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 409, description = "`recheck_changed`: one isn't flagged anymore, or its category changed. None was kept.", body = ErrorEnvelope),
    ),
)]
pub async fn keep(
    State(state): State<AppState>,
    Extension(current): Extension<Current>,
    Body(body): Body<KeepSlips>,
) -> Result<StatusCode, ApiError> {
    db::keep_slips(
        &state.pool,
        &seen(body.rows),
        current.login.user_id,
        state.now(),
    )
    .await
    .map_err(refused)?;
    Ok(StatusCode::NO_CONTENT)
}
