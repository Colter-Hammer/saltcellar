//! The accuracy page (docs/spec/m3-categorization-review.md#accuracy): how often the categories the
//! app gave were changed, and how often its first suggestion was picked in Review.

use axum::Json;
use axum::extract::State;
use domain::accuracy::{self, Counts};
use serde::Serialize;
use utoipa::ToSchema;

use crate::error::ErrorEnvelope;
use crate::{ApiError, AppState};

/// How well the app categorizes. "Recent" is the last 90 days.
#[derive(Serialize, ToSchema)]
pub struct Accuracy {
    /// Recent transactions the app categorized by itself.
    recent: AppliedCounts,
    /// Those a rule categorized.
    recent_rule: AppliedCounts,
    /// Those their payee's history categorized.
    recent_history: AppliedCounts,
    /// More than 2% of the recent ones were changed.
    warning: bool,
    /// Recent Review picks where the payee's history suggested first.
    history_suggestions: SuggestionPicks,
    /// Recent Review picks where the classifier suggested first.
    classifier_suggestions: SuggestionPicks,
    /// Every month the app categorized any, oldest first.
    months: Vec<AccuracyMonth>,
}

#[derive(Serialize, ToSchema)]
pub struct AppliedCounts {
    /// Transactions the app categorized by itself.
    applied: u64,
    /// Those a person has since moved to another category or split.
    changed: u64,
}

#[derive(Serialize, ToSchema)]
pub struct SuggestionPicks {
    /// Transactions categorized in Review that had a suggestion.
    shown: u32,
    /// Those that got the first one.
    picked: u32,
}

#[derive(Serialize, ToSchema)]
pub struct AccuracyMonth {
    /// `YYYY-MM`, when the app got the transactions, in the household's timezone.
    month: String,
    #[serde(flatten)]
    counts: AppliedCounts,
}

impl From<Counts> for AppliedCounts {
    fn from(counts: Counts) -> Self {
        AppliedCounts {
            applied: counts.applied as u64,
            changed: counts.changed as u64,
        }
    }
}

impl From<db::Picks> for SuggestionPicks {
    fn from(picks: db::Picks) -> Self {
        SuggestionPicks {
            shown: picks.shown,
            picked: picks.picked,
        }
    }
}

/// `GET /api/v1/categorizer-accuracy`: how well the app categorizes, worked out as asked.
#[utoipa::path(
    get,
    path = "/api/v1/categorizer-accuracy",
    operation_id = "getCategorizerAccuracy",
    responses(
        (status = 200, description = "The numbers.", body = Accuracy),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
    ),
)]
pub async fn get(State(state): State<AppState>) -> Result<Json<Accuracy>, ApiError> {
    let household = db::household(&state.pool)
        .await?
        .ok_or_else(|| ApiError::internal(&"setup is done but there's no household"))?;
    let tz = jiff::tz::TimeZone::get(household.timezone.name())
        .map_err(|error| ApiError::internal(&error))?;
    let now = state.now();
    let report = accuracy::report(&db::auto_applied(&state.pool).await?, now, &tz);
    let (history, classifier) = db::review_picks(&state.pool, now - accuracy::RECENT).await?;
    Ok(Json(Accuracy {
        recent: report.recent.into(),
        recent_rule: report.recent_rule.into(),
        recent_history: report.recent_history.into(),
        warning: report.recent.worth_a_warning(),
        history_suggestions: history.into(),
        classifier_suggestions: classifier.into(),
        months: report
            .months
            .into_iter()
            .map(|month| AccuracyMonth {
                month: format!("{:04}-{:02}", month.year, month.month),
                counts: month.counts.into(),
            })
            .collect(),
    }))
}
