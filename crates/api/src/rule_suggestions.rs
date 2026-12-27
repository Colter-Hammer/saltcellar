//! The rules the app proposes (docs/spec/m3-categorization-review.md#rule-suggestions): a person
//! accepts one, changed or not, or dismisses it.

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use serde::Serialize;
use utoipa::ToSchema;

use crate::categories::Created;
use crate::error::{Body, ErrorEnvelope, Id};
use crate::rules::{RuleAction, RuleCondition, RuleContent};
use crate::session::Current;
use crate::{ApiError, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/rule-suggestions", get(list))
        .route("/rule-suggestions/{id}/accept", post(accept))
        .route("/rule-suggestions/{id}/dismiss", post(dismiss))
}

/// A rule the app proposes.
#[derive(Serialize, ToSchema)]
pub struct RuleSuggestion {
    id: i64,
    /// The payee whose transactions brought it.
    #[schema(required)]
    payee_id: Option<i64>,
    /// All must match.
    conditions: Vec<RuleCondition>,
    actions: Vec<RuleAction>,
    /// Accepting it also sets the payee back from always review to auto, since no rule reaches an
    /// always-review payee.
    drops_always_review: bool,
}

/// The suggestions waiting for a person.
#[derive(Serialize, ToSchema)]
pub struct RuleSuggestionList {
    /// Oldest first.
    suggestions: Vec<RuleSuggestion>,
}

/// `GET /api/v1/rule-suggestions`: the rules the app proposes, not accepted or dismissed yet.
#[utoipa::path(
    get,
    path = "/api/v1/rule-suggestions",
    operation_id = "getRuleSuggestions",
    responses(
        (status = 200, description = "The suggestions waiting, oldest first.", body = RuleSuggestionList),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
    ),
)]
pub async fn list(State(state): State<AppState>) -> Result<Json<RuleSuggestionList>, ApiError> {
    let suggestions = db::rule_suggestions(&state.pool).await?;
    Ok(Json(RuleSuggestionList {
        suggestions: suggestions
            .into_iter()
            .map(|suggestion| RuleSuggestion {
                id: suggestion.id,
                payee_id: suggestion.payee_id,
                drops_always_review: suggestion.drops_always_review(),
                conditions: suggestion.conditions.iter().map(Into::into).collect(),
                actions: suggestion.actions.into_iter().map(Into::into).collect(),
            })
            .collect(),
    }))
}

/// `POST /api/v1/rule-suggestions/{id}/accept`: adds the rule sent, enabled: the suggested one,
/// as the person left it. The suggestion is settled, and isn't made again.
#[utoipa::path(
    post,
    path = "/api/v1/rule-suggestions/{id}/accept",
    operation_id = "acceptRuleSuggestion",
    params(("id" = i64, Path, description = "The suggestion.")),
    request_body = RuleContent,
    responses(
        (status = 201, description = "The rule's id.", body = Created),
        (status = 400, description = "`invalid_body`.", body = ErrorEnvelope),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`: no such suggestion waits.", body = ErrorEnvelope),
        (status = 422, description = "`validation_failed`: as for adding a rule.", body = ErrorEnvelope),
    ),
)]
pub async fn accept(
    State(state): State<AppState>,
    Extension(current): Extension<Current>,
    Id(id): Id,
    Body(body): Body<RuleContent>,
) -> Result<(StatusCode, Json<Created>), ApiError> {
    let rule = body.check()?;
    let user = current.login.user_id;
    match db::accept_rule_suggestion(&state.pool, id, rule.as_new(), user).await {
        Ok(id) => Ok((StatusCode::CREATED, Json(Created { id }))),
        Err(db::RuleError::NotFound) => Err(no_such_suggestion()),
        Err(error) => Err(error.into()),
    }
}

/// `POST /api/v1/rule-suggestions/{id}/dismiss`: turns a suggestion down. What brought it doesn't
/// suggest it again.
#[utoipa::path(
    post,
    path = "/api/v1/rule-suggestions/{id}/dismiss",
    operation_id = "dismissRuleSuggestion",
    params(("id" = i64, Path, description = "The suggestion.")),
    responses(
        (status = 204, description = "It's dismissed."),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
        (status = 404, description = "`not_found`: no such suggestion waits.", body = ErrorEnvelope),
    ),
)]
pub async fn dismiss(State(state): State<AppState>, Id(id): Id) -> Result<StatusCode, ApiError> {
    if !db::dismiss_rule_suggestion(&state.pool, id).await? {
        return Err(no_such_suggestion());
    }
    Ok(StatusCode::NO_CONTENT)
}

fn no_such_suggestion() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "not_found",
        "This suggestion isn't waiting anymore.",
    )
}
