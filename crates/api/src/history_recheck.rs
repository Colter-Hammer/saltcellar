//! The history re-check (docs/spec/m3-categorization-review.md#history-re-check): the past
//! transactions whose category disagrees with their payee's strong majority. Reading it changes
//! nothing.

use axum::extract::State;
use axum::{Json, Router, routing::get};
use serde::Serialize;
use utoipa::ToSchema;

use crate::error::ErrorEnvelope;
use crate::{ApiError, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/history-recheck", get(list))
}

/// What the re-check found.
#[derive(Serialize, ToSchema)]
pub struct HistoryRecheck {
    /// The payees with likely slips, the most slips first; empty when there's nothing to fix.
    payees: Vec<RecheckPayee>,
}

/// "Usually Gas (47 of 49)", and the transactions that aren't.
#[derive(Serialize, ToSchema)]
pub struct RecheckPayee {
    payee_id: i64,
    payee: String,
    /// The category most of its transactions have: the fix proposed.
    usual_category_id: i64,
    usual_rows: u64,
    /// All its transactions in one category, those kept earlier included. Split ones and transfers
    /// don't count.
    categorized_rows: u64,
    /// The likely slips, newest first; never empty.
    flagged: Vec<RecheckRow>,
}

/// A transaction that's likely in the wrong category.
#[derive(Serialize, ToSchema)]
pub struct RecheckRow {
    /// The transaction's id.
    id: i64,
    /// `YYYY-MM-DD`.
    date: String,
    /// In minor units: negative is money out.
    amount_minor: i64,
    /// The category it has now.
    category_id: i64,
}

/// `GET /api/v1/history-recheck`: re-checks the whole history as it is now. Nothing changes; a
/// transaction the household kept is never listed again.
#[utoipa::path(
    get,
    path = "/api/v1/history-recheck",
    operation_id = "getHistoryRecheck",
    responses(
        (status = 200, description = "The payees with likely slips.", body = HistoryRecheck),
        (status = 401, description = "`login_required`: no live session.", body = ErrorEnvelope),
    ),
)]
pub async fn list(State(state): State<AppState>) -> Result<Json<HistoryRecheck>, ApiError> {
    let payees = db::history_recheck(&state.pool).await?;
    Ok(Json(HistoryRecheck {
        payees: payees
            .into_iter()
            .map(|found| RecheckPayee {
                payee_id: found.payee_id,
                payee: found.payee,
                usual_category_id: found.usual_category_id,
                usual_rows: found.usual_rows as u64,
                categorized_rows: found.categorized_rows as u64,
                flagged: found
                    .flagged
                    .into_iter()
                    .map(|row| RecheckRow {
                        id: row.id,
                        date: row.date.to_string(),
                        amount_minor: row.amount.minor(),
                        category_id: row.category_id,
                    })
                    .collect(),
            })
            .collect(),
    }))
}
