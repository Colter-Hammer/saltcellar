//! The household's payees, for the entry form and Settings › Rules & payees
//! (docs/spec/m3-categorization-review.md#rules--payees).

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, put};
use domain::history_vote::ReviewMode;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::error::{Body, ErrorEnvelope, Id};
use crate::{ApiError, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/payees", get(list))
        .route("/payees/{id}/review-mode", put(set_review_mode))
}

/// How a payee's new transactions are categorized: the normal way, always to Review, or never.
#[derive(Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum PayeeReviewMode {
    Auto,
    Always,
    Never,
}

impl From<ReviewMode> for PayeeReviewMode {
    fn from(mode: ReviewMode) -> Self {
        match mode {
            ReviewMode::Auto => PayeeReviewMode::Auto,
            ReviewMode::Always => PayeeReviewMode::Always,
            ReviewMode::Never => PayeeReviewMode::Never,
        }
    }
}

impl From<PayeeReviewMode> for ReviewMode {
    fn from(mode: PayeeReviewMode) -> Self {
        match mode {
            PayeeReviewMode::Auto => ReviewMode::Auto,
            PayeeReviewMode::Always => ReviewMode::Always,
            PayeeReviewMode::Never => ReviewMode::Never,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct Payee {
    id: i64,
    name: String,
    review_mode: PayeeReviewMode,
}

/// Every payee the household has.
#[derive(Serialize, ToSchema)]
pub struct PayeeList {
    /// By name, ignoring case.
    payees: Vec<Payee>,
}

/// `GET /api/v1/payees`: every payee, with its review setting.
#[utoipa::path(
    get,
    path = "/api/v1/payees",
    operation_id = "getPayees",
    responses(
        (status = 200, description = "Every payee, by name.", body = PayeeList),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
    ),
)]
pub async fn list(State(state): State<AppState>) -> Result<Json<PayeeList>, ApiError> {
    let payees = db::payees(&state.pool).await?;
    Ok(Json(PayeeList {
        payees: payees
            .into_iter()
            .map(|payee| Payee {
                id: payee.id,
                name: payee.name,
                review_mode: payee.review_mode.into(),
            })
            .collect(),
    }))
}

#[derive(Deserialize, ToSchema)]
pub struct ReviewModeChange {
    review_mode: PayeeReviewMode,
}

/// `PUT /api/v1/payees/{id}/review-mode`: sets a payee's review setting.
#[utoipa::path(
    put,
    path = "/api/v1/payees/{id}/review-mode",
    operation_id = "setPayeeReviewMode",
    params(("id" = i64, Path, description = "The payee.")),
    request_body = ReviewModeChange,
    responses(
        (status = 204, description = "The setting is saved."),
        (status = 400, description = "`invalid_body`.", body = ErrorEnvelope),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`: no such payee.", body = ErrorEnvelope),
    ),
)]
pub async fn set_review_mode(
    State(state): State<AppState>,
    Id(id): Id,
    Body(body): Body<ReviewModeChange>,
) -> Result<StatusCode, ApiError> {
    if !db::set_review_mode(&state.pool, id, body.review_mode.into()).await? {
        return Err(crate::error::not_found().await);
    }
    Ok(StatusCode::NO_CONTENT)
}
