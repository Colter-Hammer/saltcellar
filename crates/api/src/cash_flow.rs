//! The cash flow report (docs/spec/m4-budgets-reports.md#reports).

use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use domain::YearMonth;
use serde::Serialize;
use utoipa::ToSchema;

use crate::error::ErrorEnvelope;
use crate::spending::{CategorySpending, GroupSpending, RangeQuery, range};
use crate::{ApiError, AppState};

/// The most calendar months a report can cover.
const MAX_MONTHS: i64 = 600;

pub fn routes() -> Router<AppState> {
    Router::new().route("/reports/cash-flow", get(show))
}

/// One income category's net amount in a month.
#[derive(Serialize, ToSchema)]
pub struct IncomeCategory {
    /// The category's id.
    category_id: i64,
    /// The income group's id.
    group_id: i64,
    /// The category's name.
    name: String,
    /// The month's net amount in the category, in the original sign: money in is positive.
    amount_minor: i64,
}

/// One month's income, spending, saved and left over.
#[derive(Serialize, ToSchema)]
pub struct CashFlowMonth {
    /// The month, `YYYY-MM`.
    month: String,
    /// Lines in income-group categories, in their original sign.
    income_minor: i64,
    /// Lines in expense-group categories plus Uncategorized, sign flipped.
    spending_minor: i64,
    /// Net money moved from budgeted into tracking accounts; money coming back out is negative.
    saved_minor: i64,
    /// Income − Spending − Saved.
    left_over_minor: i64,
    /// Each income category with a line this month, in the categories' order.
    income_categories: Vec<IncomeCategory>,
    /// The spending groups with a line this month, in the categories' order.
    spending_groups: Vec<GroupSpending>,
    /// Null if no line this month is without a category.
    uncategorized_minor: Option<i64>,
}

/// Income, spending, saved and left over for each month of a range.
#[derive(Serialize, ToSchema)]
pub struct CashFlowReport {
    /// Every month from the first day's to the last day's, oldest first.
    months: Vec<CashFlowMonth>,
}

/// `GET /api/v1/reports/cash-flow`: income, spending, saved and left over for each month in a
/// range of days.
#[utoipa::path(
    get,
    path = "/api/v1/reports/cash-flow",
    operation_id = "getCashFlowReport",
    params(RangeQuery),
    responses(
        (status = 200, description = "Each month's income, spending, saved and left over.", body = CashFlowReport),
        (status = 400, description = "`invalid_filter`: `from` or `to` isn't a date, they're the wrong way round, or the range covers more than 600 months.", body = ErrorEnvelope),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
    ),
)]
pub async fn show(
    State(state): State<AppState>,
    query: Result<Query<RangeQuery>, QueryRejection>,
) -> Result<Json<CashFlowReport>, ApiError> {
    let (from, to) = range(query)?;
    let months = YearMonth::of(from).months_until(YearMonth::of(to)) + 1;
    if months > MAX_MONTHS {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_filter",
            "Give a range of at most 600 months.",
        ));
    }
    let report = db::cash_flow(&state.pool, from, to).await?;
    Ok(Json(CashFlowReport {
        months: report
            .months
            .into_iter()
            .map(|month| CashFlowMonth {
                month: month.month.to_string(),
                income_minor: month.income.minor(),
                spending_minor: month.spending.minor(),
                saved_minor: month.saved.minor(),
                left_over_minor: month.left_over.minor(),
                income_categories: month
                    .income_categories
                    .into_iter()
                    .map(|category| IncomeCategory {
                        category_id: category.category_id,
                        group_id: category.group_id,
                        name: category.name,
                        amount_minor: category.amount.minor(),
                    })
                    .collect(),
                spending_groups: month
                    .spending_groups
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
                uncategorized_minor: month.uncategorized.map(domain::Money::minor),
            })
            .collect(),
    }))
}
