//! The household's payees, for the entry form, Settings › Rules & payees and the look-alike
//! prompt (docs/spec/m3-categorization-review.md#rules--payees).

use std::collections::BTreeMap;

use axum::Json;
use axum::Router;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use domain::history_vote::ReviewMode;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::error::{Body, ErrorEnvelope, Id};
use crate::{ApiError, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/payees", get(list))
        .route("/payees/{id}/review-mode", put(set_review_mode))
        .route("/payees/{id}/merge", post(merge))
        .route(
            "/payees/{id}/aliases",
            get(aliases).post(add_alias).delete(remove_alias),
        )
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
    /// The older payees this one looks like, to offer "Same as …? Merge". Nothing is merged
    /// until the household does it.
    look_alikes: Vec<i64>,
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
                look_alikes: payee.look_alikes,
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

impl From<db::PayeeError> for ApiError {
    fn from(error: db::PayeeError) -> Self {
        let wrong = |field: &str, message: String| {
            ApiError::validation(
                message.clone(),
                BTreeMap::from([(field.to_owned(), message)]),
            )
        };
        match error {
            db::PayeeError::NotFound => {
                ApiError::new(StatusCode::NOT_FOUND, "not_found", "There's no such payee.")
            }
            db::PayeeError::NoSuchKept => wrong("into", "There's no such payee to keep.".into()),
            db::PayeeError::SamePayee => wrong("into", "Choose a different payee.".into()),
            db::PayeeError::BlankSpelling => wrong(
                "spelling",
                "Enter the bank's name for the payee, not only numbers.".into(),
            ),
            db::PayeeError::Taken(name) => wrong(
                "spelling",
                format!("That spelling already belongs to {name}."),
            ),
            db::PayeeError::Database(error) => error.into(),
        }
    }
}

#[derive(Deserialize, ToSchema)]
pub struct PayeeMerge {
    /// The payee to keep.
    into: i64,
}

/// What a merge moved.
#[derive(Serialize, ToSchema)]
pub struct PayeeMerged {
    /// Transactions now under the kept payee.
    transactions: u64,
}

/// `POST /api/v1/payees/{id}/merge`: merges this payee into another, which keeps its name and
/// review setting. This one's transactions and aliases move over, its name becomes an alias of
/// the kept one, and it's removed. It can't be undone.
#[utoipa::path(
    post,
    path = "/api/v1/payees/{id}/merge",
    operation_id = "mergePayee",
    params(("id" = i64, Path, description = "The payee to remove.")),
    request_body = PayeeMerge,
    responses(
        (status = 200, description = "Merged.", body = PayeeMerged),
        (status = 400, description = "`invalid_body`.", body = ErrorEnvelope),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`: no such payee.", body = ErrorEnvelope),
        (status = 422, description = "`validation_failed`: `into`.", body = ErrorEnvelope),
    ),
)]
pub async fn merge(
    State(state): State<AppState>,
    Id(id): Id,
    Body(body): Body<PayeeMerge>,
) -> Result<Json<PayeeMerged>, ApiError> {
    let transactions = db::merge_payees(&state.pool, id, body.into).await?;
    Ok(Json(PayeeMerged { transactions }))
}

/// A payee's aliases: the spellings of bank text that land on it.
#[derive(Serialize, ToSchema)]
pub struct PayeeAliases {
    /// Lower case without punctuation, as they're matched; in order.
    aliases: Vec<String>,
}

/// `GET /api/v1/payees/{id}/aliases`: a payee's aliases.
#[utoipa::path(
    get,
    path = "/api/v1/payees/{id}/aliases",
    operation_id = "getPayeeAliases",
    params(("id" = i64, Path, description = "The payee.")),
    responses(
        (status = 200, description = "Its aliases.", body = PayeeAliases),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`: no such payee.", body = ErrorEnvelope),
    ),
)]
pub async fn aliases(
    State(state): State<AppState>,
    Id(id): Id,
) -> Result<Json<PayeeAliases>, ApiError> {
    let aliases = db::payee_aliases(&state.pool, id).await?;
    Ok(Json(PayeeAliases { aliases }))
}

#[derive(Deserialize, ToSchema)]
pub struct NewPayeeAlias {
    /// Bank text; it's cleaned up the way a new transaction's is.
    spelling: String,
}

/// `POST /api/v1/payees/{id}/aliases`: makes a spelling land on this payee.
#[utoipa::path(
    post,
    path = "/api/v1/payees/{id}/aliases",
    operation_id = "addPayeeAlias",
    params(("id" = i64, Path, description = "The payee.")),
    request_body = NewPayeeAlias,
    responses(
        (status = 204, description = "The payee has the alias."),
        (status = 400, description = "`invalid_body`.", body = ErrorEnvelope),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`: no such payee.", body = ErrorEnvelope),
        (status = 422, description = "`validation_failed`: `spelling` is blank or another payee's.", body = ErrorEnvelope),
    ),
)]
pub async fn add_alias(
    State(state): State<AppState>,
    Id(id): Id,
    Body(body): Body<NewPayeeAlias>,
) -> Result<StatusCode, ApiError> {
    db::add_payee_alias(&state.pool, id, &body.spelling).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct AliasQuery {
    spelling: String,
}

/// `DELETE /api/v1/payees/{id}/aliases?spelling=…`: stops a spelling landing on this payee.
#[utoipa::path(
    delete,
    path = "/api/v1/payees/{id}/aliases",
    operation_id = "removePayeeAlias",
    params(
        ("id" = i64, Path, description = "The payee."),
        ("spelling" = String, Query, description = "The alias, as it's listed."),
    ),
    responses(
        (status = 204, description = "The payee no longer has the alias."),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`: the payee has no such alias.", body = ErrorEnvelope),
    ),
)]
pub async fn remove_alias(
    State(state): State<AppState>,
    Id(id): Id,
    query: Result<Query<AliasQuery>, QueryRejection>,
) -> Result<StatusCode, ApiError> {
    let removed = match query {
        Ok(Query(query)) => db::remove_payee_alias(&state.pool, id, &query.spelling).await?,
        Err(_) => false,
    };
    if !removed {
        return Err(crate::error::not_found().await);
    }
    Ok(StatusCode::NO_CONTENT)
}
