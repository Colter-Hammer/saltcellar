//! The Review inbox (docs/spec/m3-categorization-review.md#review): the transactions waiting for a
//! person to categorize them, oldest first, how many there are for the tab's badge, and Undo.

use axum::extract::{Extension, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::error::{ErrorEnvelope, Id};
use crate::payees::PayeeReviewMode;
use crate::session::Current;
use crate::transactions::TransactionRow;
use crate::{ApiError, AppState};

/// Rows on a page unless the call asks for another number, and the most it can ask for.
const PAGE: u32 = 20;
const MOST: u32 = 100;

/// The routes, behind the login.
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/review", get(inbox))
        .route("/review/count", get(count))
        .route("/review/{id}/undo", post(undo))
}

/// A category to suggest for a waiting transaction.
#[derive(Serialize, ToSchema)]
pub struct ReviewSuggestion {
    category_id: i64,
    category: String,
    /// How sure it is, 0 to 100: the share of the payee's past transactions in it.
    confidence: u32,
}

/// A transaction waiting in Review.
#[derive(Serialize, ToSchema)]
pub struct ReviewItem {
    transaction: TransactionRow,
    /// Null when it has no payee.
    #[schema(required = true)]
    payee_id: Option<i64>,
    /// The payee's review setting; null when it has no payee.
    #[schema(required = true)]
    review_mode: Option<PayeeReviewMode>,
    /// Why it's here, like "new payee"; null for one from before the app categorized.
    #[schema(required = true)]
    reason: Option<String>,
    /// At most three, best first; empty when there's nothing to go on.
    suggestions: Vec<ReviewSuggestion>,
}

/// A page of the Review inbox, oldest first.
#[derive(Serialize, ToSchema)]
pub struct ReviewPage {
    items: Vec<ReviewItem>,
    /// Pass it back as `after` for the next page; null on the last.
    #[schema(required = true)]
    next_cursor: Option<String>,
}

/// How many transactions wait in Review.
#[derive(Serialize, ToSchema)]
pub struct ReviewCount {
    count: u32,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ReviewQuery {
    /// The `next_cursor` of the page before; leave it out for the oldest rows.
    after: Option<String>,
    /// How many rows, 1 to 100; 20 if left out.
    limit: Option<u32>,
}

/// `GET /api/v1/review`: a page of the transactions waiting for a category, oldest first.
#[utoipa::path(
    get,
    path = "/api/v1/review",
    operation_id = "getReview",
    params(ReviewQuery),
    responses(
        (status = 200, description = "The page.", body = ReviewPage),
        (status = 400, description = "`invalid_page`: `after` isn't a cursor or `limit` is out of range.", body = ErrorEnvelope),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
    ),
)]
pub async fn inbox(
    State(state): State<AppState>,
    query: Result<Query<ReviewQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<Json<ReviewPage>, ApiError> {
    let invalid = || {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_page",
            "That page of Review can't be found.",
        )
    };
    let Query(query) = query.map_err(|_| invalid())?;
    let after = query
        .after
        .as_deref()
        .map(str::parse)
        .transpose()
        .map_err(|_| invalid())?;
    let limit = query.limit.unwrap_or(PAGE);
    if !(1..=MOST).contains(&limit) {
        return Err(invalid());
    }
    let page = db::review_inbox(&state.pool, after, limit).await?;
    Ok(Json(ReviewPage {
        items: page.items.into_iter().map(Into::into).collect(),
        next_cursor: page.next.map(|cursor| cursor.to_string()),
    }))
}

impl From<db::ReviewItem> for ReviewItem {
    fn from(item: db::ReviewItem) -> Self {
        ReviewItem {
            transaction: item.row.into(),
            payee_id: item.payee_id,
            review_mode: item.review_mode.map(Into::into),
            reason: item.reason,
            suggestions: item
                .suggestions
                .into_iter()
                .map(|suggestion| ReviewSuggestion {
                    category_id: suggestion.category_id,
                    category: suggestion.category,
                    confidence: u32::try_from(suggestion.votes * 100 / suggestion.of.max(1))
                        .unwrap_or_default(),
                })
                .collect(),
        }
    }
}

/// `GET /api/v1/review/count`: how many transactions wait in Review, for the badge.
#[utoipa::path(
    get,
    path = "/api/v1/review/count",
    operation_id = "getReviewCount",
    responses(
        (status = 200, description = "The count.", body = ReviewCount),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
    ),
)]
pub async fn count(State(state): State<AppState>) -> Result<Json<ReviewCount>, ApiError> {
    let count = db::review_count(&state.pool).await?;
    Ok(Json(ReviewCount {
        count: u32::try_from(count).unwrap_or(u32::MAX),
    }))
}

/// `POST /api/v1/review/{id}/undo`: takes back the category, split or transfer the login gave a
/// transaction that waited in Review; it waits again, exactly as before.
#[utoipa::path(
    post,
    path = "/api/v1/review/{id}/undo",
    operation_id = "undoReview",
    params(("id" = i64, Path, description = "The transaction.")),
    responses(
        (status = 204, description = "It's as it was."),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`: there's no such transaction.", body = ErrorEnvelope),
        (status = 409, description = "`cant_undo`: it had a category before, someone else decided it, or it changed since.", body = ErrorEnvelope),
    ),
)]
pub async fn undo(
    State(state): State<AppState>,
    Extension(current): Extension<Current>,
    Id(id): Id,
) -> Result<StatusCode, ApiError> {
    // A transfer's other side goes through the pipeline, so not in the middle of a sync.
    let _rows = state.rows_lock.lock().await;
    db::undo_review(&state.pool, id, current.login.user_id, state.now())
        .await
        .map_err(|error| match error {
            db::ReviewUndoError::NotFound => ApiError::new(
                StatusCode::NOT_FOUND,
                "not_found",
                "There's no such transaction.",
            ),
            db::ReviewUndoError::CantUndo => ApiError::new(
                StatusCode::CONFLICT,
                "cant_undo",
                "This transaction changed since, so that can't be undone.",
            ),
            db::ReviewUndoError::Db(error) => error.into(),
        })?;
    Ok(StatusCode::NO_CONTENT)
}
