//! Settings › Rules & payees: the rules (docs/spec/m3-categorization-review.md#4-rules).

use std::collections::BTreeMap;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Extension, Json, Router};
use domain::Money;
use domain::categories::Name;
use domain::rules::{
    Action, Condition, Direction, Pattern, PatternError, check_actions, check_conditions,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::categories::Created;
use crate::error::{Body, ErrorEnvelope, Id};
use crate::session::Current;
use crate::{ApiError, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/rules", get(list).post(create))
        .route("/rules/{id}", put(update).delete(delete))
        .route("/rules/{id}/enabled", put(set_enabled))
        .route("/rules/{id}/past", get(count_past).post(apply_to_past))
}

/// One thing a transaction must be. Amounts are signed: money out is negative. Text ignores case.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RuleCondition {
    PayeeIs {
        payee_id: i64,
    },
    /// The bank's own description.
    DescriptionContains {
        text: String,
    },
    /// A regular expression over the bank's own description, without backreferences or look-around.
    DescriptionMatches {
        pattern: String,
    },
    AmountIs {
        amount_minor: i64,
    },
    /// Both ends included, in either order.
    AmountBetween {
        from_minor: i64,
        to_minor: i64,
    },
    MoneyIn,
    MoneyOut,
    AccountIs {
        account_id: i64,
    },
    /// The bank's own label for the transaction, from an imported file.
    BankCategoryIs {
        text: String,
    },
    BankCategoryContains {
        text: String,
    },
}

impl From<&Condition> for RuleCondition {
    fn from(condition: &Condition) -> Self {
        match condition {
            Condition::PayeeIs(id) => RuleCondition::PayeeIs { payee_id: *id },
            Condition::DescriptionContains(text) => {
                RuleCondition::DescriptionContains { text: text.clone() }
            }
            Condition::DescriptionMatches(pattern) => RuleCondition::DescriptionMatches {
                pattern: pattern.as_str().to_owned(),
            },
            Condition::AmountIs(amount) => RuleCondition::AmountIs {
                amount_minor: amount.minor(),
            },
            Condition::AmountBetween(from, to) => RuleCondition::AmountBetween {
                from_minor: from.minor(),
                to_minor: to.minor(),
            },
            Condition::AmountDirection(Direction::In) => RuleCondition::MoneyIn,
            Condition::AmountDirection(Direction::Out) => RuleCondition::MoneyOut,
            Condition::AccountIs(id) => RuleCondition::AccountIs { account_id: *id },
            Condition::BankCategoryIs(text) => RuleCondition::BankCategoryIs { text: text.clone() },
            Condition::BankCategoryContains(text) => {
                RuleCondition::BankCategoryContains { text: text.clone() }
            }
        }
    }
}

impl TryFrom<RuleCondition> for Condition {
    type Error = PatternError;

    fn try_from(condition: RuleCondition) -> Result<Self, PatternError> {
        Ok(match condition {
            RuleCondition::PayeeIs { payee_id } => Condition::PayeeIs(payee_id),
            RuleCondition::DescriptionContains { text } => Condition::DescriptionContains(text),
            RuleCondition::DescriptionMatches { pattern } => {
                Condition::DescriptionMatches(Pattern::new(&pattern)?)
            }
            RuleCondition::AmountIs { amount_minor } => {
                Condition::AmountIs(Money::from_minor(amount_minor))
            }
            RuleCondition::AmountBetween {
                from_minor,
                to_minor,
            } => {
                Condition::AmountBetween(Money::from_minor(from_minor), Money::from_minor(to_minor))
            }
            RuleCondition::MoneyIn => Condition::AmountDirection(Direction::In),
            RuleCondition::MoneyOut => Condition::AmountDirection(Direction::Out),
            RuleCondition::AccountIs { account_id } => Condition::AccountIs(account_id),
            RuleCondition::BankCategoryIs { text } => Condition::BankCategoryIs(text),
            RuleCondition::BankCategoryContains { text } => Condition::BankCategoryContains(text),
        })
    }
}

/// What a matched rule does. At most one of `set_category`, `send_to_review` and
/// `mark_transfer_to`, and one `rename_payee`.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RuleAction {
    SetCategory {
        category_id: i64,
    },
    /// Gives the transaction this payee.
    RenamePayee {
        payee_id: i64,
    },
    SendToReview,
    AddTag {
        tag_id: i64,
    },
    /// A transfer to this account for money out, from it for money in.
    MarkTransferTo {
        account_id: i64,
    },
}

impl From<Action> for RuleAction {
    fn from(action: Action) -> Self {
        match action {
            Action::SetCategory(category_id) => RuleAction::SetCategory { category_id },
            Action::RenamePayee(payee_id) => RuleAction::RenamePayee { payee_id },
            Action::SendToReview => RuleAction::SendToReview,
            Action::AddTag(tag_id) => RuleAction::AddTag { tag_id },
            Action::MarkTransferTo(account_id) => RuleAction::MarkTransferTo { account_id },
        }
    }
}

impl From<RuleAction> for Action {
    fn from(action: RuleAction) -> Self {
        match action {
            RuleAction::SetCategory { category_id } => Action::SetCategory(category_id),
            RuleAction::RenamePayee { payee_id } => Action::RenamePayee(payee_id),
            RuleAction::SendToReview => Action::SendToReview,
            RuleAction::AddTag { tag_id } => Action::AddTag(tag_id),
            RuleAction::MarkTransferTo { account_id } => Action::MarkTransferTo(account_id),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct Rule {
    id: i64,
    name: String,
    /// A disabled rule is skipped.
    enabled: bool,
    /// All must match.
    conditions: Vec<RuleCondition>,
    actions: Vec<RuleAction>,
}

/// Every rule the household has.
#[derive(Serialize, ToSchema)]
pub struct RuleList {
    /// In the order they're tried, the most specific first; only the first that matches applies.
    rules: Vec<Rule>,
}

/// `GET /api/v1/rules`: every rule, disabled ones included.
#[utoipa::path(
    get,
    path = "/api/v1/rules",
    operation_id = "getRules",
    responses(
        (status = 200, description = "Every rule, in the order they're tried.", body = RuleList),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
    ),
)]
pub async fn list(State(state): State<AppState>) -> Result<Json<RuleList>, ApiError> {
    let rules = db::rules(&state.pool).await?;
    Ok(Json(RuleList {
        rules: rules
            .into_iter()
            .map(|db::StoredRule { rule, enabled }| Rule {
                id: rule.id,
                name: rule.name,
                enabled,
                conditions: rule.conditions.iter().map(Into::into).collect(),
                actions: rule.actions.into_iter().map(Into::into).collect(),
            })
            .collect(),
    }))
}

#[derive(Deserialize, ToSchema)]
pub struct RuleContent {
    name: String,
    /// At least one; all must match.
    conditions: Vec<RuleCondition>,
    /// At least one.
    actions: Vec<RuleAction>,
}

/// A [`RuleContent`] that makes sense; what it names may still not exist.
pub(crate) struct Checked {
    name: Name,
    conditions: Vec<Condition>,
    actions: Vec<Action>,
}

impl RuleContent {
    pub(crate) fn check(self) -> Result<Checked, ApiError> {
        let mut fields = BTreeMap::new();
        let mut wrong = |field: &str, message: String| {
            fields.insert(field.to_owned(), message);
        };
        let name = Name::new(&self.name)
            .map_err(|error| wrong("name", error.to_string()))
            .ok();
        let conditions = self
            .conditions
            .into_iter()
            .map(Condition::try_from)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| pattern_message(&error))
            .and_then(|conditions| {
                check_conditions(&conditions).map_err(|error| error.to_string())?;
                Ok(conditions)
            })
            .map_err(|message| wrong("conditions", message))
            .ok();
        let actions: Vec<Action> = self.actions.into_iter().map(Into::into).collect();
        if let Err(error) = check_actions(&actions) {
            wrong("actions", error.to_string());
        }
        match (name, conditions) {
            (Some(name), Some(conditions)) if fields.is_empty() => Ok(Checked {
                name,
                conditions,
                actions,
            }),
            _ => Err(ApiError::validation("Check the rule.", fields)),
        }
    }
}

impl Checked {
    pub(crate) fn as_new(&self) -> db::NewRule<'_> {
        db::NewRule {
            name: &self.name,
            conditions: &self.conditions,
            actions: &self.actions,
        }
    }
}

fn pattern_message(error: &PatternError) -> String {
    match error {
        PatternError::Empty => "Enter a pattern.".to_owned(),
        PatternError::TooLong => "That pattern is too long.".to_owned(),
        PatternError::Invalid(_) => {
            "That pattern isn't one the app can use: check its brackets and symbols.".to_owned()
        }
    }
}

impl From<db::RuleError> for ApiError {
    fn from(error: db::RuleError) -> Self {
        let missing = |field: &str, what: &str| {
            ApiError::validation(
                "Check the rule.",
                BTreeMap::from([(field.to_owned(), format!("There's no such {what}."))]),
            )
        };
        match error {
            db::RuleError::NotFound => no_such_rule(),
            db::RuleError::MissingInConditions(what) => missing("conditions", what),
            db::RuleError::MissingInActions(what) => missing("actions", what),
            db::RuleError::Db(error) => error.into(),
        }
    }
}

fn no_such_rule() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "not_found", "There's no such rule.")
}

/// `POST /api/v1/rules`: adds a rule, enabled. It applies to transactions that arrive from now on.
#[utoipa::path(
    post,
    path = "/api/v1/rules",
    operation_id = "addRule",
    request_body = RuleContent,
    responses(
        (status = 201, description = "The rule's id.", body = Created),
        (status = 400, description = "`invalid_body`.", body = ErrorEnvelope),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 422, description = "`validation_failed`: `name`, `conditions` (none, blank text, an unusable pattern, a payee or account that doesn't exist) or `actions` (none, two that contradict each other, a category, payee, tag or account that doesn't exist).", body = ErrorEnvelope),
    ),
)]
pub async fn create(
    State(state): State<AppState>,
    Extension(current): Extension<Current>,
    Body(body): Body<RuleContent>,
) -> Result<(StatusCode, Json<Created>), ApiError> {
    let rule = body.check()?;
    let id = db::create_rule(&state.pool, rule.as_new(), current.login.user_id).await?;
    Ok((StatusCode::CREATED, Json(Created { id })))
}

/// `PUT /api/v1/rules/{id}`: replaces a rule's name, conditions and actions. It stays enabled or
/// disabled, and what it did to earlier transactions stays.
#[utoipa::path(
    put,
    path = "/api/v1/rules/{id}",
    operation_id = "changeRule",
    params(("id" = i64, Path, description = "The rule.")),
    request_body = RuleContent,
    responses(
        (status = 204, description = "The rule is changed."),
        (status = 400, description = "`invalid_body`.", body = ErrorEnvelope),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`: no such rule.", body = ErrorEnvelope),
        (status = 422, description = "`validation_failed`: as for adding one.", body = ErrorEnvelope),
    ),
)]
pub async fn update(
    State(state): State<AppState>,
    Id(id): Id,
    Body(body): Body<RuleContent>,
) -> Result<StatusCode, ApiError> {
    let rule = body.check()?;
    db::update_rule(&state.pool, id, rule.as_new()).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema)]
pub struct RuleEnabled {
    enabled: bool,
}

/// `PUT /api/v1/rules/{id}/enabled`: turns a rule on or off.
#[utoipa::path(
    put,
    path = "/api/v1/rules/{id}/enabled",
    operation_id = "setRuleEnabled",
    params(("id" = i64, Path, description = "The rule.")),
    request_body = RuleEnabled,
    responses(
        (status = 204, description = "The rule is on or off."),
        (status = 400, description = "`invalid_body`.", body = ErrorEnvelope),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`: no such rule.", body = ErrorEnvelope),
    ),
)]
pub async fn set_enabled(
    State(state): State<AppState>,
    Id(id): Id,
    Body(body): Body<RuleEnabled>,
) -> Result<StatusCode, ApiError> {
    if !db::set_rule_enabled(&state.pool, id, body.enabled).await? {
        return Err(no_such_rule());
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /api/v1/rules/{id}`: deletes a rule. What it did to earlier transactions stays.
#[utoipa::path(
    delete,
    path = "/api/v1/rules/{id}",
    operation_id = "deleteRule",
    params(("id" = i64, Path, description = "The rule.")),
    responses(
        (status = 204, description = "The rule is gone."),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`: no such rule.", body = ErrorEnvelope),
    ),
)]
pub async fn delete(State(state): State<AppState>, Id(id): Id) -> Result<StatusCode, ApiError> {
    if !db::delete_rule(&state.pool, id).await? {
        return Err(no_such_rule());
    }
    Ok(StatusCode::NO_CONTENT)
}

/// How many past transactions a rule changes.
#[derive(Serialize, ToSchema)]
pub struct PastTransactions {
    transactions: u64,
}

/// `GET /api/v1/rules/{id}/past`: how many past transactions applying the rule would change. Only
/// uncategorized and auto-categorized ones that no rule tried earlier matches; none for a disabled
/// rule.
#[utoipa::path(
    get,
    path = "/api/v1/rules/{id}/past",
    operation_id = "countPastTransactions",
    params(("id" = i64, Path, description = "The rule.")),
    responses(
        (status = 200, description = "How many it would change.", body = PastTransactions),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`: no such rule.", body = ErrorEnvelope),
    ),
)]
pub async fn count_past(
    State(state): State<AppState>,
    Id(id): Id,
) -> Result<Json<PastTransactions>, ApiError> {
    let transactions = db::count_past_matches(&state.pool, id)
        .await?
        .ok_or_else(no_such_rule)?;
    Ok(Json(PastTransactions { transactions }))
}

/// `POST /api/v1/rules/{id}/past`: applies the rule to the past transactions
/// `GET /api/v1/rules/{id}/past` counts. What a person set is never touched.
#[utoipa::path(
    post,
    path = "/api/v1/rules/{id}/past",
    operation_id = "applyToPastTransactions",
    params(("id" = i64, Path, description = "The rule.")),
    responses(
        (status = 200, description = "How many it changed.", body = PastTransactions),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`: no such rule.", body = ErrorEnvelope),
    ),
)]
pub async fn apply_to_past(
    State(state): State<AppState>,
    Id(id): Id,
) -> Result<Json<PastTransactions>, ApiError> {
    let transactions = db::apply_rule_to_past(&state.pool, id)
        .await?
        .ok_or_else(no_such_rule)?;
    Ok(Json(PastTransactions { transactions }))
}
