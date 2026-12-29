//! The Spending report (docs/spec/m4-budgets-reports.md#reports).

use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use domain::Date;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::error::ErrorEnvelope;
use crate::{ApiError, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/reports/spending", get(show))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct RangeQuery {
    /// The first day, `YYYY-MM-DD`.
    from: String,
    /// The last day, `YYYY-MM-DD`, not before `from`.
    to: String,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct CategorySpending {
    pub(crate) category_id: i64,
    pub(crate) name: String,
    pub(crate) spent_minor: i64,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct GroupSpending {
    pub(crate) group_id: i64,
    pub(crate) name: String,
    pub(crate) spent_minor: i64,
    /// The categories with a line in the range, in the categories' order.
    pub(crate) categories: Vec<CategorySpending>,
}

/// Spending over a range of days. It's positive; refunds and money in can make it negative.
/// The groups' and `uncategorized_minor` add up to `total_minor`.
#[derive(Serialize, ToSchema)]
pub struct SpendingReport {
    /// The spending groups with a line in the range, in the categories' order.
    groups: Vec<GroupSpending>,
    /// Null if no line in the range is without a category.
    uncategorized_minor: Option<i64>,
    total_minor: i64,
}

/// `GET /api/v1/reports/spending`: what was spent over a range of days, by group and category.
#[utoipa::path(
    get,
    path = "/api/v1/reports/spending",
    operation_id = "getSpendingReport",
    params(RangeQuery),
    responses(
        (status = 200, description = "The range's spending.", body = SpendingReport),
        (status = 400, description = "`invalid_filter`: `from` or `to` isn't a date, or they're the wrong way round.", body = ErrorEnvelope),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
    ),
)]
pub async fn show(
    State(state): State<AppState>,
    query: Result<Query<RangeQuery>, QueryRejection>,
) -> Result<Json<SpendingReport>, ApiError> {
    let (from, to) = range(query)?;
    let report = db::spending(&state.pool, from, to).await?;
    Ok(Json(SpendingReport {
        groups: report
            .groups
            .into_iter()
            .map(|group| GroupSpending {
                group_id: group.id,
                name: group.name,
                spent_minor: group.spent.minor(),
                categories: group
                    .categories
                    .into_iter()
                    .map(|category| CategorySpending {
                        category_id: category.id,
                        name: category.name,
                        spent_minor: category.spent.minor(),
                    })
                    .collect(),
            })
            .collect(),
        uncategorized_minor: report.uncategorized.map(domain::Money::minor),
        total_minor: report.total.minor(),
    }))
}

pub(crate) fn range(
    query: Result<Query<RangeQuery>, QueryRejection>,
) -> Result<(Date, Date), ApiError> {
    let invalid = || {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_filter",
            "Give a first and a last day, like 2027-01-31, in that order.",
        )
    };
    let Query(query) = query.map_err(|_| invalid())?;
    let from: Date = query.from.parse().map_err(|_| invalid())?;
    let to: Date = query.to.parse().map_err(|_| invalid())?;
    if from > to {
        return Err(invalid());
    }
    Ok((from, to))
}
