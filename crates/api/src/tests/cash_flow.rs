//! Cash flow by month through the API: income, spending, saved and left over.

use axum::http::StatusCode;
use domain::{Date, YearMonth};
use serde_json::{Value, json};

use super::budgets::call;
use super::spending::{report, row, stocked};
use super::{App, get, send, set_up};

async fn cash_flow(app: &App, from: &str, to: &str) -> Value {
    let uri = format!("/api/v1/reports/cash-flow?from={from}&to={to}");
    let (status, body) = call(app, "GET", &uri, &Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

fn month<'a>(body: &'a Value, month: &str) -> &'a Value {
    body["months"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["month"] == month)
        .unwrap_or_else(|| panic!("no month {month} in {body}"))
}

fn zero_month(month: &str) -> Value {
    json!({
        "month": month,
        "income_minor": 0,
        "spending_minor": 0,
        "saved_minor": 0,
        "left_over_minor": 0,
        "income_categories": [],
        "spending_groups": [],
        "uncategorized_minor": null,
    })
}

async fn transfer(
    app: &App,
    from_account: i64,
    to_account: i64,
    from_txn: Option<i64>,
    to_txn: Option<i64>,
    state: &str,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO transfers (from_txn_id, to_txn_id, from_account_id, to_account_id,
                                matched_by, state)
         VALUES (?, ?, ?, ?, 'manual', ?) RETURNING id",
    )
    .bind(from_txn)
    .bind(to_txn)
    .bind(from_account)
    .bind(to_account)
    .bind(state)
    .fetch_one(&app.pool)
    .await
    .unwrap()
}

async fn confirmed(app: &App, from_account: i64, to_account: i64, date: &str, amount: i64) {
    let out = row(app, from_account, date, None, -amount).await;
    let into = row(app, to_account, date, None, amount).await;
    transfer(
        app,
        from_account,
        to_account,
        Some(out),
        Some(into),
        "confirmed",
    )
    .await;
}

#[tokio::test]
async fn saved_is_net_movements_between_budgeted_and_tracking() {
    let app = stocked().await;
    // September: budgeted -> tracking, 500.00.
    confirmed(&app, 1, 2, "2026-09-10", 50_000).await;
    // October: tracking -> budgeted, 200.00.
    confirmed(&app, 2, 1, "2026-10-10", 20_000).await;
    // November: both ways in one month: +500.00 - 200.00 = +300.00.
    confirmed(&app, 1, 2, "2026-11-05", 50_000).await;
    confirmed(&app, 2, 1, "2026-11-20", 20_000).await;

    let body = cash_flow(&app, "2026-09-01", "2026-11-30").await;
    assert_eq!(
        body,
        json!({ "months": [
            {
                "month": "2026-09",
                "income_minor": 0,
                "spending_minor": 0,
                "saved_minor": 50_000,
                "left_over_minor": -50_000,
                "income_categories": [],
                "spending_groups": [],
                "uncategorized_minor": null,
            },
            {
                "month": "2026-10",
                "income_minor": 0,
                "spending_minor": 0,
                "saved_minor": -20_000,
                "left_over_minor": 20_000,
                "income_categories": [],
                "spending_groups": [],
                "uncategorized_minor": null,
            },
            {
                "month": "2026-11",
                "income_minor": 0,
                "spending_minor": 0,
                "saved_minor": 30_000,
                "left_over_minor": -30_000,
                "income_categories": [],
                "spending_groups": [],
                "uncategorized_minor": null,
            },
        ] })
    );
}

#[tokio::test]
async fn a_one_leg_transfer_counts_once_with_the_right_sign() {
    let app = stocked().await;
    // Budgeted -> tracking with only the budgeted leg: +500.00.
    let out = row(&app, 1, "2026-09-05", None, -50_000).await;
    transfer(&app, 1, 2, Some(out), None, "confirmed").await;
    // Tracking -> budgeted with only the budgeted leg: -200.00.
    let into = row(&app, 1, "2026-09-06", None, 20_000).await;
    transfer(&app, 2, 1, None, Some(into), "confirmed").await;
    // Budgeted -> tracking with only to_txn_id set: +70.00.
    let tracked = row(&app, 2, "2026-09-07", None, 7_000).await;
    transfer(&app, 1, 2, None, Some(tracked), "confirmed").await;

    let body = cash_flow(&app, "2026-09-01", "2026-09-30").await;
    assert_eq!(
        body,
        json!({ "months": [{
            "month": "2026-09",
            "income_minor": 0,
            "spending_minor": 0,
            "saved_minor": 37_000,
            "left_over_minor": -37_000,
            "income_categories": [],
            "spending_groups": [],
            "uncategorized_minor": null,
        }] })
    );
}

#[tokio::test]
async fn a_transfer_candidate_counts_nowhere() {
    let app = stocked().await;
    let out = row(&app, 1, "2026-09-10", None, -50_000).await;
    let into = row(&app, 2, "2026-09-10", None, 50_000).await;
    transfer(&app, 1, 2, Some(out), Some(into), "suggested").await;

    let body = cash_flow(&app, "2026-09-01", "2026-09-30").await;
    assert_eq!(body, json!({ "months": [zero_month("2026-09")] }));
}

#[tokio::test]
async fn a_confirmed_budgeted_to_budgeted_transfer_counts_nowhere() {
    let app = stocked().await;
    confirmed(&app, 1, 3, "2026-09-10", 10_000).await;
    confirmed(&app, 3, 1, "2026-09-12", 4_000).await;

    let body = cash_flow(&app, "2026-09-01", "2026-09-30").await;
    assert_eq!(body, json!({ "months": [zero_month("2026-09")] }));
}

#[tokio::test]
async fn legs_in_different_months_count_in_the_from_leg_s_month() {
    let app = stocked().await;
    // Budgeted -> tracking: from leg 30 Sep, to leg 2 Oct.
    let out = row(&app, 1, "2026-09-30", None, -50_000).await;
    let into = row(&app, 2, "2026-10-02", None, 50_000).await;
    transfer(&app, 1, 2, Some(out), Some(into), "confirmed").await;
    // Tracking -> budgeted: from leg 30 Sep, to leg 2 Oct.
    let out = row(&app, 2, "2026-09-30", None, -30_000).await;
    let into = row(&app, 1, "2026-10-02", None, 30_000).await;
    transfer(&app, 2, 1, Some(out), Some(into), "confirmed").await;

    let body = cash_flow(&app, "2026-09-01", "2026-10-31").await;
    assert_eq!(month(&body, "2026-09")["saved_minor"], 20_000);
    assert_eq!(month(&body, "2026-09")["left_over_minor"], -20_000);
    assert_eq!(*month(&body, "2026-10"), zero_month("2026-10"));

    let october = cash_flow(&app, "2026-10-01", "2026-10-31").await;
    assert_eq!(october, json!({ "months": [zero_month("2026-10")] }));
}

#[tokio::test]
async fn mixed_month_totals_and_parts_are_exact() {
    let app = stocked().await;
    sqlx::query(
        "INSERT INTO categories (id, group_id, name, sort_order) VALUES (6, 4, 'Bonus', 1)",
    )
    .execute(&app.pool)
    .await
    .unwrap();

    // Income: a paycheck, a second income category, and a clawback.
    row(&app, 1, "2026-09-01", Some(5), 500_000).await;
    row(&app, 1, "2026-09-15", Some(6), 100_000).await;
    row(&app, 3, "2026-09-20", Some(5), -30_000).await;
    // Spending in two groups, with a refund.
    row(&app, 1, "2026-09-02", Some(1), -60_000).await;
    row(&app, 1, "2026-09-03", Some(2), -25_000).await;
    row(&app, 1, "2026-09-04", Some(3), -12_000).await;
    row(&app, 1, "2026-09-10", Some(1), 10_000).await;
    // Uncategorized outflow.
    row(&app, 1, "2026-09-11", None, -4_000).await;
    // Split across two categories.
    let split = row(&app, 1, "2026-09-12", None, -15_000).await;
    sqlx::query(
        "INSERT INTO transaction_splits (transaction_id, category_id, amount_minor)
         VALUES (?1, 1, -9000), (?1, 2, -6000)",
    )
    .bind(split)
    .execute(&app.pool)
    .await
    .unwrap();
    // A transfer to tracking.
    confirmed(&app, 1, 2, "2026-09-13", 50_000).await;

    let body = cash_flow(&app, "2026-09-01", "2026-09-30").await;
    let expected = json!({
        "month": "2026-09",
        "income_minor": 570_000,
        "spending_minor": 106_000,
        "saved_minor": 50_000,
        "left_over_minor": 414_000,
        "income_categories": [
            { "category_id": 5, "group_id": 4, "name": "Salary", "amount_minor": 470_000 },
            { "category_id": 6, "group_id": 4, "name": "Bonus", "amount_minor": 100_000 },
        ],
        "spending_groups": [
            {
                "group_id": 1,
                "name": "Everyday",
                "spent_minor": 90_000,
                "categories": [
                    { "category_id": 1, "name": "Gas", "spent_minor": 59_000 },
                    { "category_id": 2, "name": "Food", "spent_minor": 31_000 },
                ],
            },
            {
                "group_id": 2,
                "name": "Fun",
                "spent_minor": 12_000,
                "categories": [
                    { "category_id": 3, "name": "Games", "spent_minor": 12_000 },
                ],
            },
        ],
        "uncategorized_minor": 4_000,
    });
    assert_eq!(body, json!({ "months": [expected.clone()] }));

    let entry = &body["months"][0];
    let income_parts: i64 = entry["income_categories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|category| category["amount_minor"].as_i64().unwrap())
        .sum();
    assert_eq!(Some(income_parts), entry["income_minor"].as_i64());
    let spending_parts: i64 = entry["spending_groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["spent_minor"].as_i64().unwrap())
        .sum::<i64>()
        + entry["uncategorized_minor"].as_i64().unwrap_or(0);
    assert_eq!(Some(spending_parts), entry["spending_minor"].as_i64());
}

async fn months_match_the_spending_report(app: &App, from: &str, to: &str) -> Value {
    let from_date: Date = from.parse().unwrap();
    let to_date: Date = to.parse().unwrap();
    let body = cash_flow(app, from, to).await;
    let mut total = 0;
    for entry in body["months"].as_array().unwrap() {
        let month: YearMonth = entry["month"].as_str().unwrap().parse().unwrap();
        let first = month.first_day().max(from_date).to_string();
        let last = month.last_day().min(to_date).to_string();
        let spending = report(app, &first, &last).await;
        assert_eq!(entry["spending_minor"], spending["total_minor"], "{entry}");
        assert_eq!(entry["spending_groups"], spending["groups"], "{entry}");
        assert_eq!(
            entry["uncategorized_minor"], spending["uncategorized_minor"],
            "{entry}"
        );
        total += entry["spending_minor"].as_i64().unwrap();
    }
    let whole = report(app, from, to).await;
    assert_eq!(total, whole["total_minor"].as_i64().unwrap(), "{body}");
    body
}

#[tokio::test]
async fn each_month_s_spending_matches_the_spending_report() {
    let app = stocked().await;
    // September.
    row(&app, 1, "2026-09-05", Some(1), -10_000).await;
    let split = row(&app, 1, "2026-09-12", None, -5_000).await;
    sqlx::query(
        "INSERT INTO transaction_splits (transaction_id, category_id, amount_minor)
         VALUES (?1, 1, -3000), (?1, 2, -2000)",
    )
    .bind(split)
    .execute(&app.pool)
    .await
    .unwrap();
    row(&app, 1, "2026-09-20", None, -700).await;
    row(&app, 1, "2026-09-25", Some(3), 1_500).await;
    // October.
    row(&app, 1, "2026-10-03", Some(2), -8_000).await;
    row(&app, 1, "2026-10-10", None, 200).await;
    // November.
    row(&app, 1, "2026-11-05", Some(3), -3_000).await;
    row(&app, 1, "2026-11-10", Some(5), 90_000).await;
    row(&app, 1, "2026-11-18", Some(1), -4_000).await;
    row(&app, 1, "2026-11-25", None, -600).await;

    let whole = months_match_the_spending_report(&app, "2026-09-01", "2026-11-30").await;
    assert_eq!(whole["months"].as_array().unwrap().len(), 3);

    let partial = months_match_the_spending_report(&app, "2026-09-10", "2026-11-15").await;
    assert_eq!(partial["months"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn an_uncategorized_inflow_lowers_spending_not_income() {
    let app = stocked().await;
    row(&app, 1, "2026-09-01", Some(5), 10_000).await;
    row(&app, 1, "2026-09-10", None, -5_000).await;
    row(&app, 1, "2026-09-12", None, 2_000).await;

    let body = cash_flow(&app, "2026-09-01", "2026-09-30").await;
    assert_eq!(
        body,
        json!({ "months": [{
            "month": "2026-09",
            "income_minor": 10_000,
            "spending_minor": 3_000,
            "saved_minor": 0,
            "left_over_minor": 7_000,
            "income_categories": [
                { "category_id": 5, "group_id": 4, "name": "Salary", "amount_minor": 10_000 },
            ],
            "spending_groups": [],
            "uncategorized_minor": 3_000,
        }] })
    );
}

#[tokio::test]
async fn empty_months_across_a_year_are_present_in_order() {
    let app = stocked().await;
    row(&app, 1, "2026-12-15", Some(1), -1_000).await;
    row(&app, 1, "2027-02-10", Some(5), 5_000).await;

    let body = cash_flow(&app, "2026-11-01", "2027-03-31").await;
    assert_eq!(
        body,
        json!({ "months": [
            zero_month("2026-11"),
            {
                "month": "2026-12",
                "income_minor": 0,
                "spending_minor": 1_000,
                "saved_minor": 0,
                "left_over_minor": -1_000,
                "income_categories": [],
                "spending_groups": [{
                    "group_id": 1,
                    "name": "Everyday",
                    "spent_minor": 1_000,
                    "categories": [
                        { "category_id": 1, "name": "Gas", "spent_minor": 1_000 },
                    ],
                }],
                "uncategorized_minor": null,
            },
            zero_month("2027-01"),
            {
                "month": "2027-02",
                "income_minor": 5_000,
                "spending_minor": 0,
                "saved_minor": 0,
                "left_over_minor": 5_000,
                "income_categories": [
                    { "category_id": 5, "group_id": 4, "name": "Salary", "amount_minor": 5_000 },
                ],
                "spending_groups": [],
                "uncategorized_minor": null,
            },
            zero_month("2027-03"),
        ] })
    );
}

#[tokio::test]
async fn a_range_that_is_not_two_dates_in_order_is_refused() {
    let app = stocked().await;
    for query in [
        "",
        "?from=2026-10-01",
        "?from=2026-10-01&to=soon",
        "?from=2026-02-30&to=2026-03-01",
        "?from=2026-10-02&to=2026-10-01",
    ] {
        let uri = format!("/api/v1/reports/cash-flow{query}");
        let (status, body) = call(&app, "GET", &uri, &Value::Null).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(body["error"]["code"], "invalid_filter", "{query}");
    }
}

#[tokio::test]
async fn a_report_covers_at_most_six_hundred_months() {
    let app = stocked().await;
    // 601 calendar months: January 2026 through January 2076.
    let uri = "/api/v1/reports/cash-flow?from=2026-01-01&to=2076-01-01";
    let (status, body) = call(&app, "GET", uri, &Value::Null).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_filter");

    // 600 calendar months is allowed.
    let uri = "/api/v1/reports/cash-flow?from=2026-01-01&to=2075-12-31";
    let (status, body) = call(&app, "GET", uri, &Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let entries = body["months"].as_array().unwrap();
    assert_eq!(entries.len(), 600);
    assert_eq!(entries[0]["month"], "2026-01");
    assert_eq!(entries[599]["month"], "2075-12");
}

#[tokio::test]
async fn the_cash_flow_report_needs_a_login() {
    let app = set_up().await;
    let uri = "/api/v1/reports/cash-flow?from=2026-01-01&to=2026-01-31";
    let (status, body) = send(app.router.clone(), get(uri)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "login_required");
}

#[tokio::test]
async fn an_excluded_transfer_leg_still_counts_as_saved() {
    let app = stocked().await;
    let out = row(&app, 1, "2026-09-10", None, -8_000).await;
    let into = row(&app, 2, "2026-09-10", None, 8_000).await;
    sqlx::query("UPDATE transactions SET exclude_from_budget = 1 WHERE id = ?")
        .bind(out)
        .execute(&app.pool)
        .await
        .unwrap();
    transfer(&app, 1, 2, Some(out), Some(into), "confirmed").await;

    let body = cash_flow(&app, "2026-09-01", "2026-09-30").await;
    assert_eq!(
        body,
        json!({ "months": [{
            "month": "2026-09",
            "income_minor": 0,
            "spending_minor": 0,
            "saved_minor": 8_000,
            "left_over_minor": -8_000,
            "income_categories": [],
            "spending_groups": [],
            "uncategorized_minor": null,
        }] })
    );
}
