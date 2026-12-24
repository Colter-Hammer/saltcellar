//! The Transfers screen (docs/spec/m3-categorization-review.md#transfers-screen): the Transfer
//! candidates, the recent matched transfers, and Confirm, Not a transfer and Unmatch.

use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Serialize;
use utoipa::ToSchema;

use crate::error::{ErrorEnvelope, Id};
use crate::session::Current;
use crate::{ApiError, AppState};

/// The routes, behind the login.
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/transfers", get(list))
        .route("/transfers/{id}/confirm", post(confirm))
        .route("/transfers/{id}/reject", post(reject))
        .route("/transfers/{id}/unmatch", post(unmatch))
}

/// One side of a transfer.
#[derive(Serialize, ToSchema)]
pub struct TransferLeg {
    transaction_id: i64,
    /// `YYYY-MM-DD`.
    date: String,
    /// In minor units: negative is money out.
    amount_minor: i64,
    #[schema(required = true)]
    payee: Option<String>,
    raw_description: String,
}

/// Money moved between two of the household's accounts, or maybe so.
#[derive(Serialize, ToSchema)]
pub struct Transfer {
    id: i64,
    /// The account the money left.
    from_account: String,
    /// The account it entered.
    to_account: String,
    /// The transaction in `from_account`; null when it's gone.
    #[schema(required = true)]
    from: Option<TransferLeg>,
    /// The transaction in `to_account`; null when it's gone.
    #[schema(required = true)]
    to: Option<TransferLeg>,
    /// Its two sides no longer match, or one is gone.
    mismatch: bool,
}

/// What the Transfers screen lists.
#[derive(Serialize, ToSchema)]
pub struct TransferList {
    /// Possible transfers to confirm or reject, newest first.
    candidates: Vec<Transfer>,
    /// Matched transfers: those that no longer match first, then the 50 newest.
    matched: Vec<Transfer>,
}

impl From<db::TransferLeg> for TransferLeg {
    fn from(leg: db::TransferLeg) -> Self {
        TransferLeg {
            transaction_id: leg.transaction_id,
            date: leg.date,
            amount_minor: leg.amount_minor,
            payee: leg.payee,
            raw_description: leg.raw_description,
        }
    }
}

impl From<db::Transfer> for Transfer {
    fn from(transfer: db::Transfer) -> Self {
        Transfer {
            id: transfer.id,
            from_account: transfer.from_account,
            to_account: transfer.to_account,
            from: transfer.from.map(Into::into),
            to: transfer.to.map(Into::into),
            mismatch: transfer.mismatch,
        }
    }
}

fn refused(error: db::TransferError) -> ApiError {
    match error {
        db::TransferError::NotFound => ApiError::new(
            StatusCode::NOT_FOUND,
            "not_found",
            "That transfer isn't there any more.",
        ),
        db::TransferError::Changed => ApiError::new(
            StatusCode::CONFLICT,
            "transfer_changed",
            "That transfer changed since you opened this page.",
        ),
        db::TransferError::Db(error) => error.into(),
    }
}

/// `GET /api/v1/transfers`: the Transfer candidates and the recent matched transfers.
#[utoipa::path(
    get,
    path = "/api/v1/transfers",
    operation_id = "getTransfers",
    responses(
        (status = 200, description = "Both lists.", body = TransferList),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
    ),
)]
pub async fn list(State(state): State<AppState>) -> Result<Json<TransferList>, ApiError> {
    let found = db::transfers(&state.pool).await?;
    Ok(Json(TransferList {
        candidates: found.candidates.into_iter().map(Into::into).collect(),
        matched: found.matched.into_iter().map(Into::into).collect(),
    }))
}

/// `POST /api/v1/transfers/{id}/confirm`: makes a Transfer candidate a transfer. Neither side counts
/// as spending or has a category.
#[utoipa::path(
    post,
    path = "/api/v1/transfers/{id}/confirm",
    operation_id = "confirmTransfer",
    params(("id" = i64, Path, description = "The transfer.")),
    responses(
        (status = 204, description = "It's a transfer."),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`: there's no such transfer.", body = ErrorEnvelope),
        (status = 409, description = "`transfer_changed`: it's confirmed already.", body = ErrorEnvelope),
    ),
)]
pub async fn confirm(
    State(state): State<AppState>,
    Extension(current): Extension<Current>,
    Id(id): Id,
) -> Result<StatusCode, ApiError> {
    db::confirm_transfer(&state.pool, id, current.login.user_id)
        .await
        .map_err(refused)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/v1/transfers/{id}/reject`: a Transfer candidate isn't one. Each side is categorized
/// or waits in Review like any new transaction, and the two are never paired again.
#[utoipa::path(
    post,
    path = "/api/v1/transfers/{id}/reject",
    operation_id = "rejectTransfer",
    params(("id" = i64, Path, description = "The transfer.")),
    responses(
        (status = 204, description = "The pair is gone."),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`: there's no such transfer.", body = ErrorEnvelope),
        (status = 409, description = "`transfer_changed`: it's confirmed already.", body = ErrorEnvelope),
    ),
)]
pub async fn reject(State(state): State<AppState>, Id(id): Id) -> Result<StatusCode, ApiError> {
    // The pipeline runs over every waiting row, so not in the middle of a sync's.
    let _rows = state.rows_lock.lock().await;
    db::reject_transfer(&state.pool, id, state.now())
        .await
        .map_err(refused)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/v1/transfers/{id}/unmatch`: a matched transfer isn't one after all, as for a rejected
/// candidate.
#[utoipa::path(
    post,
    path = "/api/v1/transfers/{id}/unmatch",
    operation_id = "unmatchTransfer",
    params(("id" = i64, Path, description = "The transfer.")),
    responses(
        (status = 204, description = "The pair is gone."),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`: there's no such transfer.", body = ErrorEnvelope),
        (status = 409, description = "`transfer_changed`: it's only a candidate.", body = ErrorEnvelope),
    ),
)]
pub async fn unmatch(State(state): State<AppState>, Id(id): Id) -> Result<StatusCode, ApiError> {
    let _rows = state.rows_lock.lock().await;
    db::unmatch_transfer(&state.pool, id, state.now())
        .await
        .map_err(refused)?;
    Ok(StatusCode::NO_CONTENT)
}
