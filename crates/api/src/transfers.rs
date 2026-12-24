//! The Transfers screen (docs/spec/m3-categorization-review.md#transfers-screen): the Transfer
//! candidates, the lone legs, the recent transfers, and Confirm, Not a transfer and Unmatch; and
//! making one transaction a transfer, for a lone leg and for Review's Transfer.

use std::collections::BTreeMap;

use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::error::{Body, ErrorEnvelope, Id};
use crate::session::Current;
use crate::transactions::Transaction;
use crate::{ApiError, AppState};

/// The routes, behind the login.
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/transfers", get(list))
        .route("/transfers/{id}/confirm", post(confirm))
        .route("/transfers/{id}/reject", post(reject))
        .route("/transfers/{id}/unmatch", post(unmatch))
        .route("/transactions/{id}/transfer", put(make))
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
    /// The transaction in `from_account`; null when there's none, or it's gone (`mismatch`).
    #[schema(required = true)]
    from: Option<TransferLeg>,
    /// The transaction in `to_account`; null when there's none, or it's gone (`mismatch`).
    #[schema(required = true)]
    to: Option<TransferLeg>,
    /// Its two sides no longer match, or one is gone.
    mismatch: bool,
}

/// A transaction that looks like one side of a transfer, with no other side here.
#[derive(Serialize, ToSchema)]
pub struct LoneLeg {
    transaction: TransferLeg,
    account_id: i64,
    /// The name of the account it's in.
    account: String,
    /// Why it's here, in words; null before the app has looked at it.
    #[schema(required = true)]
    reason: Option<String>,
}

/// What the Transfers screen lists.
#[derive(Serialize, ToSchema)]
pub struct TransferList {
    /// Possible transfers to confirm or reject, newest first.
    candidates: Vec<Transfer>,
    /// Transactions with no other side, to categorize or make a transfer, newest first.
    lone: Vec<LoneLeg>,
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

/// `GET /api/v1/transfers`: the Transfer candidates, the lone legs and the recent transfers.
#[utoipa::path(
    get,
    path = "/api/v1/transfers",
    operation_id = "getTransfers",
    responses(
        (status = 200, description = "The lists.", body = TransferList),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
    ),
)]
pub async fn list(State(state): State<AppState>) -> Result<Json<TransferList>, ApiError> {
    let found = db::transfers(&state.pool).await?;
    Ok(Json(TransferList {
        candidates: found.candidates.into_iter().map(Into::into).collect(),
        lone: found
            .lone
            .into_iter()
            .map(|lone| LoneLeg {
                transaction: lone.leg.into(),
                account_id: lone.account_id,
                account: lone.account,
                reason: lone.reason,
            })
            .collect(),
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

/// The account a transaction is a transfer with.
#[derive(Deserialize, ToSchema)]
pub struct TransferWith {
    /// Any other account: where money out went, or money in came from.
    account_id: i64,
}

/// `PUT /api/v1/transactions/{id}/transfer`: makes a transaction with no category a transfer with
/// another account. Its other side is the transaction that fits in that account, now or once it
/// comes; a balances-only account never has one. `POST /api/v1/review/{id}/undo` takes it back.
#[utoipa::path(
    put,
    path = "/api/v1/transactions/{id}/transfer",
    operation_id = "makeTransfer",
    params(("id" = i64, Path, description = "The transaction.")),
    request_body = TransferWith,
    responses(
        (status = 200, description = "The transaction, now a transfer.", body = Transaction),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`: there's no such transaction.", body = ErrorEnvelope),
        (status = 409, description = "`already_decided`: it has a category, is split or is a transfer.", body = ErrorEnvelope),
        (status = 422, description = "`validation_failed`: there's no such account, or it's the transaction's own.", body = ErrorEnvelope),
    ),
)]
pub async fn make(
    State(state): State<AppState>,
    Extension(current): Extension<Current>,
    Id(id): Id,
    Body(body): Body<TransferWith>,
) -> Result<Json<Transaction>, ApiError> {
    let author = db::Author {
        user_id: current.login.user_id,
        display_name: &current.login.display_name,
        at: state.now(),
    };
    {
        let _rows = state.rows_lock.lock().await;
        db::make_transfer(&state.pool, id, body.account_id, &author)
            .await
            .map_err(|error| match error {
                db::MakeTransferError::NotFound => ApiError::new(
                    StatusCode::NOT_FOUND,
                    "not_found",
                    "There's no such transaction.",
                ),
                db::MakeTransferError::NoSuchAccount => ApiError::validation(
                    "That account can't be the other side.",
                    BTreeMap::from([(
                        "account_id".to_owned(),
                        "Choose another account.".to_owned(),
                    )]),
                ),
                db::MakeTransferError::Decided => ApiError::new(
                    StatusCode::CONFLICT,
                    "already_decided",
                    "That transaction was decided since you opened this page.",
                ),
                db::MakeTransferError::Db(error) => error.into(),
            })?;
    }
    crate::transactions::get(State(state), Id(id)).await
}
