//! Budget vs. actual for a month (docs/spec/m4-budgets-reports.md#budgets).

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use domain::budgets::{BarColor, Status, Window, bar_color, status};
use domain::{Date, Money};
use serde::Serialize;
use utoipa::ToSchema;

use crate::budgets::{BudgetWindow, MonthQuery, asked_month};
use crate::error::ErrorEnvelope;
use crate::{ApiError, AppState};

/// How spending compares with the share of the window that has passed.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BudgetStatus {
    OnTrack,
    AheadOfPace,
    Over,
}

/// The bar's color, by the share of the target spent, whatever the date.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BudgetColor {
    Accent,
    NearLimit,
    Over,
}

/// A target against what was spent in one window. Spending is positive; refunds can make it
/// negative.
#[derive(Serialize, ToSchema)]
pub struct BudgetProgress {
    window: BudgetWindow,
    target_minor: i64,
    spent_minor: i64,
    /// From 0 (the window hasn't started) to 1 (it's over), today counted as passed.
    elapsed_share: f64,
    status: BudgetStatus,
    color: BudgetColor,
}

/// One budget in the window the month falls in.
#[derive(Serialize, ToSchema)]
pub struct BudgetActual {
    budget_id: i64,
    /// 1 is monthly.
    period_months: u32,
    progress: BudgetProgress,
}

#[derive(Serialize, ToSchema)]
pub struct CategoryActual {
    category_id: i64,
    name: String,
    hidden: bool,
    budget: BudgetActual,
}

#[derive(Serialize, ToSchema)]
pub struct GroupActual {
    group_id: i64,
    name: String,
    /// A Lucide icon name; null shows `folder`.
    icon: Option<String>,
    hidden: bool,
    /// The month's spending in the group, budgeted or not. It leaves out categories budgeted over
    /// multi-month windows, which are judged in their own.
    month_spent_minor: i64,
    /// Null if the group itself has none. A monthly one spent `month_spent_minor`; a multi-month
    /// one, everything in the group during its window.
    budget: Option<BudgetActual>,
    /// The budgeted categories, in order.
    categories: Vec<CategoryActual>,
}

/// A month's spending against its budgets. `total`'s spending, `not_budgeted_minor`,
/// `multi_month_minor` and `uncategorized_minor` add up to all of the month's spending.
#[derive(Serialize, ToSchema)]
pub struct BudgetMonth {
    /// `YYYY-MM`.
    month: String,
    /// Every spending group in order, hidden ones included.
    groups: Vec<GroupActual>,
    /// The monthly budgets together: each group's, or its categories' where the group has no
    /// monthly one. Null in a month without a monthly budget.
    total: Option<BudgetProgress>,
    /// The month's spending in categories that no budget covers.
    not_budgeted_minor: i64,
    /// The month's spending that only multi-month budgets cover.
    multi_month_minor: i64,
    /// The month's spending without a category yet. In no group.
    uncategorized_minor: i64,
}

/// `GET /api/v1/budgets/actuals`: what was spent against each budget of a month.
#[utoipa::path(
    get,
    path = "/api/v1/budgets/actuals",
    operation_id = "getBudgetActuals",
    params(MonthQuery),
    responses(
        (status = 200, description = "The month's budgets and spending.", body = BudgetMonth),
        (status = 400, description = "`invalid_filter`: `month` isn't `YYYY-MM`.", body = ErrorEnvelope),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
    ),
)]
pub async fn show(
    State(state): State<AppState>,
    query: Result<Query<MonthQuery>, QueryRejection>,
) -> Result<Json<BudgetMonth>, ApiError> {
    let today = state.today().await?;
    let month = asked_month(query, today)?;
    let actuals = db::budget_month(&state.pool, month).await?;
    let whole_month = Window {
        first: month,
        last: month,
    };
    Ok(Json(BudgetMonth {
        month: month.to_string(),
        groups: actuals
            .groups
            .into_iter()
            .map(|group| GroupActual {
                group_id: group.id,
                name: group.name,
                icon: group.icon,
                hidden: group.hidden,
                month_spent_minor: group.month_spent.minor(),
                budget: group.budget.map(|budget| judged(budget, today)),
                categories: group
                    .categories
                    .into_iter()
                    .map(|category| CategoryActual {
                        category_id: category.id,
                        name: category.name,
                        hidden: category.hidden,
                        budget: judged(category.budget, today),
                    })
                    .collect(),
            })
            .collect(),
        total: actuals
            .total
            .map(|(target, spent)| progress(whole_month, target, spent, today)),
        not_budgeted_minor: actuals.not_budgeted.minor(),
        multi_month_minor: actuals.multi_month.minor(),
        uncategorized_minor: actuals.uncategorized.minor(),
    }))
}

fn judged(actual: db::Actual, today: Date) -> BudgetActual {
    BudgetActual {
        budget_id: actual.budget_id,
        period_months: actual.period_months,
        progress: progress(actual.window, actual.target, actual.spent, today),
    }
}

fn progress(window: Window, target: Money, spent: Money, today: Date) -> BudgetProgress {
    let elapsed = window.elapsed(today);
    BudgetProgress {
        window: window.into(),
        target_minor: target.minor(),
        spent_minor: spent.minor(),
        elapsed_share: elapsed.share(),
        status: match status(spent, target, elapsed) {
            Status::OnTrack => BudgetStatus::OnTrack,
            Status::AheadOfPace => BudgetStatus::AheadOfPace,
            Status::Over => BudgetStatus::Over,
        },
        color: match bar_color(spent, target) {
            BarColor::Accent => BudgetColor::Accent,
            BarColor::NearLimit => BudgetColor::NearLimit,
            BarColor::Over => BudgetColor::Over,
        },
    }
}
