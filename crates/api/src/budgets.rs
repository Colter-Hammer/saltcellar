//! Budgets (docs/spec/m4-budgets-reports.md#budgets): list, add, change a target, remove.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};
use domain::budgets::{Schedule, Window};
use domain::{Date, Money, YearMonth};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::error::{Body, ErrorEnvelope, Id};
use crate::{ApiError, AppState, budget_actuals};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/budgets", get(list).post(create))
        .route("/budgets/actuals", get(budget_actuals::show))
        .route("/budgets/{id}", put(change).delete(archive))
}

/// One window of a budget: whole months, `YYYY-MM`, both ends included.
#[derive(Serialize, ToSchema)]
pub struct BudgetWindow {
    first: String,
    last: String,
}

impl From<Window> for BudgetWindow {
    fn from(window: Window) -> Self {
        BudgetWindow {
            first: window.first.to_string(),
            last: window.last.to_string(),
        }
    }
}

/// A target and the window it was set on.
#[derive(Serialize, ToSchema)]
pub struct BudgetAmount {
    /// The window's first month, `YYYY-MM`.
    window_start: String,
    target_minor: i64,
}

#[derive(Serialize, ToSchema)]
pub struct Budget {
    id: i64,
    /// Set for a category's budget, null for a group's.
    category_id: Option<i64>,
    /// The group it caps, or the one its category is in.
    group_id: i64,
    /// 1 is monthly.
    period_months: u32,
    /// The first month of the first window, `YYYY-MM`.
    start_month: String,
    /// False for a one-time budget, which has one window.
    repeats: bool,
    /// The month it was removed in; null while active. No window starts after it.
    archived_month: Option<String>,
    /// Each applies from its window on, oldest first.
    targets: Vec<BudgetAmount>,
    /// Each changes its one window, oldest first.
    overrides: Vec<BudgetAmount>,
    /// The window the listed month falls in; null if the budget has none then, a newer budget of
    /// the same group or category covers it, or its category is now in income.
    window: Option<BudgetWindow>,
    /// That window's target; null with `window`.
    target_minor: Option<i64>,
}

/// A group whose monthly category targets add up to more than its own. It never blocks a save.
#[derive(Serialize, ToSchema)]
pub struct CapWarning {
    group_id: i64,
    /// The month judged, `YYYY-MM`.
    month: String,
    group_target_minor: i64,
    categories_target_minor: i64,
}

#[derive(Serialize, ToSchema)]
pub struct BudgetList {
    /// The month the windows, targets and warnings are for, `YYYY-MM`.
    month: String,
    /// Every budget, removed ones included, oldest first.
    budgets: Vec<Budget>,
    /// Among active budgets, that month.
    cap_warnings: Vec<CapWarning>,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MonthQuery {
    /// `YYYY-MM`; left out, the current month in the household's timezone.
    month: Option<String>,
}

/// The month a request asks for; `today`'s if it names none.
pub fn asked_month(
    query: Result<Query<MonthQuery>, QueryRejection>,
    today: Date,
) -> Result<YearMonth, ApiError> {
    let invalid = || {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_filter",
            "The month has to look like 2027-01.",
        )
    };
    let Query(query) = query.map_err(|_| invalid())?;
    match query.month {
        Some(text) => text.parse().map_err(|_| invalid()),
        None => Ok(YearMonth::of(today)),
    }
}

/// `GET /api/v1/budgets`: every budget with its target history, and where it stands in one month.
#[utoipa::path(
    get,
    path = "/api/v1/budgets",
    operation_id = "getBudgets",
    params(MonthQuery),
    responses(
        (status = 200, description = "Every budget.", body = BudgetList),
        (status = 400, description = "`invalid_filter`: `month` isn't `YYYY-MM`.", body = ErrorEnvelope),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
    ),
)]
pub async fn list(
    State(state): State<AppState>,
    query: Result<Query<MonthQuery>, QueryRejection>,
) -> Result<Json<BudgetList>, ApiError> {
    let month = asked_month(query, state.today().await?)?;
    let budgets = db::budgets(&state.pool).await?;
    let cap_warnings = db::cap_warnings(&budgets, month)
        .into_iter()
        .map(|warning| warned(warning, month))
        .collect();
    let counted: BTreeSet<i64> = db::budgets_in(&budgets, month)
        .iter()
        .map(|b| b.id)
        .collect();
    Ok(Json(BudgetList {
        month: month.to_string(),
        budgets: budgets
            .iter()
            .map(|b| listed(b, month, counted.contains(&b.id)))
            .collect(),
        cap_warnings,
    }))
}

fn listed(budget: &db::Budget, month: YearMonth, counts: bool) -> Budget {
    let amounts = |list: &[(YearMonth, Money)]| {
        list.iter()
            .map(|(start, target)| BudgetAmount {
                window_start: start.to_string(),
                target_minor: target.minor(),
            })
            .collect()
    };
    Budget {
        id: budget.id,
        category_id: match budget.subject {
            db::BudgetSubject::Category(id) => Some(id),
            db::BudgetSubject::Group(_) => None,
        },
        group_id: budget.group_id,
        period_months: budget.schedule.period_months.get(),
        start_month: budget.schedule.anchor.to_string(),
        repeats: budget.schedule.repeats,
        archived_month: budget.archived_month.map(|m| m.to_string()),
        targets: amounts(&budget.targets),
        overrides: amounts(&budget.overrides),
        window: budget
            .window_in(month)
            .filter(|_| counts)
            .map(BudgetWindow::from),
        target_minor: budget.target_in(month).filter(|_| counts).map(Money::minor),
    }
}

fn warned(warning: db::CapWarning, month: YearMonth) -> CapWarning {
    CapWarning {
        group_id: warning.group_id,
        month: month.to_string(),
        group_target_minor: warning.group_target.minor(),
        categories_target_minor: warning.categories_target.minor(),
    }
}

#[derive(Deserialize, ToSchema)]
pub struct NewBudget {
    /// Give this or `group_id`, not both.
    #[serde(default)]
    category_id: Option<i64>,
    #[serde(default)]
    group_id: Option<i64>,
    /// Zero or more, in minor units.
    target_minor: i64,
    /// 1 is monthly.
    period_months: u32,
    /// The first month of the first window, `YYYY-MM`.
    start_month: String,
    /// False for a one-time budget.
    repeats: bool,
}

#[derive(Serialize, ToSchema)]
pub struct SavedBudget {
    id: i64,
    /// The warning for the budget's group in the first month over its cap, from the month saved
    /// (the first month of the window named, or of the first window) on; null if there's none. A
    /// change to one window, or to a one-time budget, is judged on that month alone.
    cap_warning: Option<CapWarning>,
}

/// The saved budget with its group's warning: in `month` alone for one window or a one-time budget,
/// or else the first from then on.
async fn saved(
    state: &AppState,
    id: i64,
    month: YearMonth,
    one_window: bool,
) -> Result<SavedBudget, ApiError> {
    let budgets = db::budgets(&state.pool).await?;
    let cap_warning = budgets.iter().find(|b| b.id == id).and_then(|saved| {
        if one_window || !saved.schedule.repeats {
            db::cap_warnings(&budgets, month)
                .into_iter()
                .find(|warning| warning.group_id == saved.group_id)
                .map(|warning| warned(warning, month))
        } else {
            db::first_cap_warning(&budgets, saved.group_id, month)
                .map(|(month, warning)| warned(warning, month))
        }
    });
    Ok(SavedBudget { id, cap_warning })
}

/// `POST /api/v1/budgets`: adds a budget for an expense group or category.
#[utoipa::path(
    post,
    path = "/api/v1/budgets",
    operation_id = "addBudget",
    request_body = NewBudget,
    responses(
        (status = 201, description = "The budget's id, and the cap warning if there is one.", body = SavedBudget),
        (status = 400, description = "`invalid_body`.", body = ErrorEnvelope),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 409, description = "`budget_overlap`: an active budget for it covers some of the same months.", body = ErrorEnvelope),
        (status = 422, description = "`validation_failed`: `category_id` or `group_id` (neither or both, none such, or income), `target_minor` (below zero), `period_months` (zero, or a window past the end of the calendar) or `start_month`.", body = ErrorEnvelope),
    ),
)]
pub async fn create(
    State(state): State<AppState>,
    Body(body): Body<NewBudget>,
) -> Result<(StatusCode, Json<SavedBudget>), ApiError> {
    let mut fields = BTreeMap::new();
    let mut wrong = |field: &str, message: &str| {
        fields.insert(field.to_owned(), message.to_owned());
    };
    let subject = match (body.category_id, body.group_id) {
        (Some(id), None) => Some(db::BudgetSubject::Category(id)),
        (None, Some(id)) => Some(db::BudgetSubject::Group(id)),
        _ => {
            wrong("category_id", "Choose one group or one category.");
            None
        }
    };
    if body.target_minor < 0 {
        wrong("target_minor", BELOW_ZERO);
    }
    let period_months = NonZeroU32::new(body.period_months);
    if period_months.is_none() {
        wrong("period_months", "A period is at least one month.");
    }
    let anchor: Option<YearMonth> = body.start_month.parse().ok();
    if anchor.is_none() {
        wrong("start_month", "Choose the first month.");
    }
    let schedule = anchor
        .zip(period_months)
        .map(|(anchor, period_months)| Schedule {
            anchor,
            period_months,
            repeats: body.repeats,
        });
    if schedule.is_some_and(|s| s.window(s.anchor).is_none()) {
        wrong("period_months", "That period is too long.");
    }
    let (Some(subject), Some(schedule), true) = (subject, schedule, fields.is_empty()) else {
        return Err(ApiError::validation("Check the budget.", fields));
    };

    let new = db::NewBudget {
        subject,
        schedule,
        target: Money::from_minor(body.target_minor),
    };
    let id = db::create_budget(&state.pool, new)
        .await
        .map_err(|error| refused(error, subject))?;
    let budget = saved(&state, id, schedule.anchor, false).await?;
    Ok((StatusCode::CREATED, Json(budget)))
}

const BELOW_ZERO: &str = "Enter zero or more.";

/// Which windows a new target is for.
#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BudgetScope {
    /// The window named and every later one.
    FromNowOn,
    /// The window named only.
    ThisWindow,
}

#[derive(Deserialize, ToSchema)]
pub struct BudgetChange {
    applies_to: BudgetScope,
    /// The first month of one of the budget's windows, `YYYY-MM`.
    window_start: String,
    /// Zero or more, in minor units.
    target_minor: i64,
}

/// `PUT /api/v1/budgets/{id}`: changes the target, from one window on or for that window only.
/// Earlier windows keep theirs. **From now on** replaces targets set to start later and the named
/// window's override.
#[utoipa::path(
    put,
    path = "/api/v1/budgets/{id}",
    operation_id = "changeBudget",
    params(("id" = i64, Path, description = "The budget.")),
    request_body = BudgetChange,
    responses(
        (status = 200, description = "Changed; the cap warning if there is one.", body = SavedBudget),
        (status = 400, description = "`invalid_body`.", body = ErrorEnvelope),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`.", body = ErrorEnvelope),
        (status = 409, description = "`budget_archived`: it was removed.", body = ErrorEnvelope),
        (status = 422, description = "`validation_failed`: `window_start` (not the first month of one of its windows) or `target_minor` (below zero).", body = ErrorEnvelope),
    ),
)]
pub async fn change(
    State(state): State<AppState>,
    Id(id): Id,
    Body(body): Body<BudgetChange>,
) -> Result<Json<SavedBudget>, ApiError> {
    let mut fields = BTreeMap::new();
    let window_start: Option<YearMonth> = body.window_start.parse().ok();
    if window_start.is_none() {
        fields.insert("window_start".to_owned(), NOT_A_WINDOW.to_owned());
    }
    if body.target_minor < 0 {
        fields.insert("target_minor".to_owned(), BELOW_ZERO.to_owned());
    }
    let (Some(window_start), true) = (window_start, fields.is_empty()) else {
        return Err(ApiError::validation("Check the budget.", fields));
    };
    let applies_to = match body.applies_to {
        BudgetScope::FromNowOn => db::AppliesTo::FromNowOn,
        BudgetScope::ThisWindow => db::AppliesTo::ThisWindow,
    };
    let one_window = applies_to == db::AppliesTo::ThisWindow;
    let target = Money::from_minor(body.target_minor);
    db::change_budget_target(&state.pool, id, applies_to, window_start, target).await?;
    Ok(Json(saved(&state, id, window_start, one_window).await?))
}

/// `DELETE /api/v1/budgets/{id}`: removes a budget. Past months keep it: its windows up to the one
/// under way stay, and no later one exists.
#[utoipa::path(
    delete,
    path = "/api/v1/budgets/{id}",
    operation_id = "removeBudget",
    params(("id" = i64, Path, description = "The budget.")),
    responses(
        (status = 204, description = "Removed, or it was already."),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`.", body = ErrorEnvelope),
    ),
)]
pub async fn archive(State(state): State<AppState>, Id(id): Id) -> Result<StatusCode, ApiError> {
    let month = YearMonth::of(state.today().await?);
    db::archive_budget(&state.pool, id, month).await?;
    Ok(StatusCode::NO_CONTENT)
}

const NOT_A_WINDOW: &str = "No window of this budget starts in that month.";

impl From<db::BudgetError> for ApiError {
    fn from(error: db::BudgetError) -> Self {
        match error {
            db::BudgetError::NotFound => ApiError::new(
                StatusCode::NOT_FOUND,
                "not_found",
                "There's no such budget.",
            ),
            db::BudgetError::Archived => ApiError::new(
                StatusCode::CONFLICT,
                "budget_archived",
                "This budget was removed. Add a new one instead.",
            ),
            db::BudgetError::NotAWindow => ApiError::validation(
                "Check the budget.",
                BTreeMap::from([("window_start".to_owned(), NOT_A_WINDOW.to_owned())]),
            ),
            db::BudgetError::Db(error) => error.into(),
            // Only adding a budget can meet these, and `refused` words them.
            error @ (db::BudgetError::NoSuchSubject
            | db::BudgetError::Income
            | db::BudgetError::Overlap { .. }) => ApiError::internal(&error),
        }
    }
}

/// Why a budget for `subject` wasn't added.
fn refused(error: db::BudgetError, subject: db::BudgetSubject) -> ApiError {
    let field = |message: &str| {
        let field = match subject {
            db::BudgetSubject::Category(_) => "category_id",
            db::BudgetSubject::Group(_) => "group_id",
        };
        ApiError::validation(
            message,
            BTreeMap::from([(field.to_owned(), message.to_owned())]),
        )
    };
    match error {
        db::BudgetError::NoSuchSubject => field("There's no such group or category."),
        db::BudgetError::Income => field("Budgets are for expense groups and categories only."),
        db::BudgetError::Overlap { name, existing } => ApiError::new(
            StatusCode::CONFLICT,
            "budget_overlap",
            format!(
                "{name} already has {}. Change its amount, or remove it first.",
                described(existing)
            ),
        ),
        error => error.into(),
    }
}

/// "a monthly budget from 2027-01".
fn described(schedule: Schedule) -> String {
    let months = schedule.period_months.get();
    if !schedule.repeats {
        return match schedule.window(schedule.anchor) {
            Some(window) if window.first != window.last => {
                format!("a one-time budget for {} to {}", window.first, window.last)
            }
            _ => format!("a one-time budget for {}", schedule.anchor),
        };
    }
    match months {
        1 => format!("a monthly budget from {}", schedule.anchor),
        _ => format!("a budget every {months} months from {}", schedule.anchor),
    }
}
