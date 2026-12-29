//! Budgets through the API: adding, changing a target, removing, and the cap warning.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use serde_json::{Value, json};

use super::{App, send, set_up, with};

pub(super) async fn call(app: &App, method: &str, uri: &str, body: &Value) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    send(app.router.clone(), with(&app.cookie, request)).await
}

/// Groups `Everyday` (1, spending) with `Gas` (1) and `Food` (2), and `Pay` (2, income) with
/// `Salary` (3). The app's clock reads October 2026.
async fn stocked() -> App {
    let app = set_up().await;
    sqlx::raw_sql(
        "INSERT INTO category_groups (id, name, kind, sort_order) VALUES
           (1, 'Everyday', 'expense', 0), (2, 'Pay', 'income', 1);
         INSERT INTO categories (id, group_id, name) VALUES
           (1, 1, 'Gas'), (2, 1, 'Food'), (3, 2, 'Salary');",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    app
}

/// A repeating budget for `subject` (`category_id` or `group_id`).
pub(super) fn budget(subject: &str, id: i64, target: i64, period: u32, start: &str) -> Value {
    json!({
        subject: id,
        "target_minor": target,
        "period_months": period,
        "start_month": start,
        "repeats": true,
    })
}

pub(super) async fn add(app: &App, body: &Value) -> Value {
    let (status, body) = call(app, "POST", "/api/v1/budgets", body).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body
}

pub(super) async fn change(
    app: &App,
    id: i64,
    applies_to: &str,
    window: &str,
    target: i64,
) -> Value {
    let body = json!({ "applies_to": applies_to, "window_start": window, "target_minor": target });
    let (status, body) = call(app, "PUT", &format!("/api/v1/budgets/{id}"), &body).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn listed(app: &App, month: &str) -> Value {
    let uri = format!("/api/v1/budgets?month={month}");
    let (status, body) = call(app, "GET", &uri, &Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

/// The first budget's target in each of `months`.
async fn targets(app: &App, months: &[&str]) -> Vec<Value> {
    let mut targets = Vec::new();
    for month in months {
        targets.push(listed(app, month).await["budgets"][0]["target_minor"].clone());
    }
    targets
}

#[tokio::test]
async fn a_budget_is_added_and_listed_with_its_window() {
    let app = stocked().await;
    let saved = add(&app, &budget("category_id", 1, 900, 3, "2026-09")).await;
    assert_eq!(saved, json!({ "id": 1, "cap_warning": null }));
    assert_eq!(
        listed(&app, "2026-10").await,
        json!({
            "month": "2026-10",
            "budgets": [{
                "id": 1,
                "category_id": 1,
                "group_id": 1,
                "period_months": 3,
                "start_month": "2026-09",
                "repeats": true,
                "archived_month": null,
                "targets": [{ "window_start": "2026-09", "target_minor": 900 }],
                "overrides": [],
                "window": { "first": "2026-09", "last": "2026-11" },
                "target_minor": 900,
            }],
            "cap_warnings": [],
        })
    );
    // Without a month, it's the household's current one.
    let (_, current) = call(&app, "GET", "/api/v1/budgets", &Value::Null).await;
    assert_eq!(current["month"], "2026-10");
    let before = listed(&app, "2026-08").await;
    assert_eq!(before["budgets"][0]["window"], Value::Null);
    assert_eq!(before["budgets"][0]["target_minor"], Value::Null);

    let (status, body) = call(&app, "GET", "/api/v1/budgets?month=soon", &Value::Null).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_filter");
}

#[tokio::test]
async fn a_target_change_leaves_earlier_windows_as_they_were() {
    let app = stocked().await;
    add(&app, &budget("category_id", 1, 400, 1, "2026-08")).await;
    change(&app, 1, "from_now_on", "2026-11", 500).await;
    let months = ["2026-08", "2026-10", "2026-11", "2027-03"];
    assert_eq!(targets(&app, &months).await, [400, 400, 500, 500]);
}

#[tokio::test]
async fn an_override_changes_only_its_own_window() {
    let app = stocked().await;
    add(&app, &budget("category_id", 1, 400, 1, "2026-10")).await;
    change(&app, 1, "this_window", "2026-12", 600).await;
    change(&app, 1, "this_window", "2026-12", 700).await;
    let months = ["2026-11", "2026-12", "2027-01"];
    assert_eq!(targets(&app, &months).await, [400, 700, 400]);
}

#[tokio::test]
async fn from_now_on_replaces_later_targets_and_that_windows_override() {
    let app = stocked().await;
    add(&app, &budget("category_id", 1, 400, 1, "2026-10")).await;
    change(&app, 1, "from_now_on", "2027-02", 800).await;
    change(&app, 1, "this_window", "2026-11", 100).await;
    change(&app, 1, "this_window", "2027-03", 900).await;
    change(&app, 1, "from_now_on", "2026-11", 500).await;
    let months = ["2026-10", "2026-11", "2027-02", "2027-03", "2027-04"];
    assert_eq!(targets(&app, &months).await, [400, 500, 500, 900, 500]);
}

#[tokio::test]
async fn a_month_that_starts_no_window_is_refused() {
    let app = stocked().await;
    add(&app, &budget("category_id", 1, 900, 3, "2026-09")).await;
    let mut once = budget("category_id", 2, 900, 3, "2026-09");
    once["repeats"] = json!(false);
    add(&app, &once).await;
    for (id, window) in [(1, "2026-10"), (1, "2026-06"), (1, "soon"), (2, "2026-12")] {
        for applies_to in ["from_now_on", "this_window"] {
            let body =
                json!({ "applies_to": applies_to, "window_start": window, "target_minor": 1 });
            let (status, body) = call(&app, "PUT", &format!("/api/v1/budgets/{id}"), &body).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{window}: {body}");
            assert_eq!(
                body["error"]["fields"]["window_start"],
                "No window of this budget starts in that month."
            );
        }
    }
    let body = listed(&app, "2026-10").await;
    for budget in body["budgets"].as_array().unwrap() {
        assert_eq!(budget["target_minor"], 900);
    }
}

#[tokio::test]
async fn a_budget_that_makes_no_sense_is_refused_field_by_field() {
    let app = stocked().await;
    let gas = budget("category_id", 1, 100, 1, "2026-10");
    let with = |field: &str, value: Value| {
        let mut body = gas.clone();
        body[field] = value;
        body
    };
    let income = "Budgets are for expense groups and categories only.";
    for (body, field, message) in [
        (
            budget("category_id", 3, 1, 1, "2026-10"),
            "category_id",
            income,
        ),
        (budget("group_id", 2, 1, 1, "2026-10"), "group_id", income),
        (
            budget("category_id", 9, 1, 1, "2026-10"),
            "category_id",
            "There's no such group or category.",
        ),
        (
            with("group_id", json!(1)),
            "category_id",
            "Choose one group or one category.",
        ),
        (
            with("category_id", Value::Null),
            "category_id",
            "Choose one group or one category.",
        ),
        (
            with("target_minor", json!(-1)),
            "target_minor",
            "Enter zero or more.",
        ),
        (
            with("period_months", json!(0)),
            "period_months",
            "A period is at least one month.",
        ),
        (
            with("period_months", json!(u32::MAX)),
            "period_months",
            "That period is too long.",
        ),
        (
            with("start_month", json!("2026-13")),
            "start_month",
            "Choose the first month.",
        ),
    ] {
        let (status, response) = call(&app, "POST", "/api/v1/budgets", &body).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{body}: {response}"
        );
        assert_eq!(response["error"]["fields"][field], message, "{body}");
    }
    assert_eq!(listed(&app, "2026-10").await["budgets"], json!([]));

    // Zero is a target.
    add(&app, &with("target_minor", json!(0))).await;
    let body =
        json!({ "applies_to": "this_window", "window_start": "2026-10", "target_minor": -1 });
    let (status, response) = call(&app, "PUT", "/api/v1/budgets/1", &body).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{response}");
}

#[tokio::test]
async fn an_overlapping_budget_is_refused_naming_the_one_there() {
    let app = stocked().await;
    add(&app, &budget("category_id", 1, 100, 1, "2026-10")).await;
    let mut tires = budget("group_id", 1, 100, 3, "2027-01");
    tires["repeats"] = json!(false);
    add(&app, &tires).await;

    for (body, message) in [
        (
            budget("category_id", 1, 1, 3, "2027-05"),
            "Gas already has a monthly budget from 2026-10. Change its amount, or remove it first.",
        ),
        (
            budget("group_id", 1, 1, 1, "2027-03"),
            "Everyday already has a one-time budget for 2027-01 to 2027-03. \
             Change its amount, or remove it first.",
        ),
    ] {
        let (status, response) = call(&app, "POST", "/api/v1/budgets", &body).await;
        assert_eq!(status, StatusCode::CONFLICT, "{response}");
        assert_eq!(response["error"]["code"], "budget_overlap");
        assert_eq!(response["error"]["message"], message);
    }
    // A window no other budget covers is free, before or after the one-time one.
    add(&app, &budget("group_id", 1, 1, 1, "2027-04")).await;
    let mut earlier = budget("category_id", 1, 1, 1, "2026-09");
    earlier["repeats"] = json!(false);
    add(&app, &earlier).await;
}

#[tokio::test]
async fn removing_a_budget_keeps_its_earlier_windows() {
    let app = stocked().await;
    add(&app, &budget("category_id", 1, 400, 3, "2026-05")).await;
    change(&app, 1, "from_now_on", "2026-08", 500).await;
    let (status, _) = call(&app, "DELETE", "/api/v1/budgets/1", &json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let months = ["2026-05", "2026-10", "2027-01"];
    assert_eq!(
        targets(&app, &months).await,
        [json!(400), json!(500), Value::Null]
    );
    // August to October was under way, so it stays whole.
    let body = listed(&app, "2026-10").await;
    assert_eq!(body["budgets"][0]["archived_month"], "2026-10");
    assert_eq!(
        body["budgets"][0]["window"],
        json!({ "first": "2026-08", "last": "2026-10" })
    );

    // Removing again, in a later month, moves nothing.
    app.wait(jiff::SignedDuration::from_hours(24 * 7));
    let (status, _) = call(&app, "DELETE", "/api/v1/budgets/1", &json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let archived: String = sqlx::query_scalar("SELECT archived_month FROM budgets")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(archived, "2026-10");
}

#[tokio::test]
async fn a_removed_budget_cannot_be_changed_and_leaves_room_for_another() {
    let app = stocked().await;
    add(&app, &budget("category_id", 1, 400, 1, "2026-10")).await;
    let (status, _) = call(&app, "DELETE", "/api/v1/budgets/1", &json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let body = json!({ "applies_to": "this_window", "window_start": "2026-10", "target_minor": 1 });
    let (status, response) = call(&app, "PUT", "/api/v1/budgets/1", &body).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(response["error"]["code"], "budget_archived");
    add(&app, &budget("category_id", 1, 700, 1, "2026-10")).await;

    for (method, body) in [("PUT", body), ("DELETE", json!({}))] {
        let (status, _) = call(&app, method, "/api/v1/budgets/9", &body).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method}");
    }
}

#[tokio::test]
async fn saves_carry_the_cap_warning_and_are_never_blocked_by_it() {
    let app = stocked().await;
    add(&app, &budget("group_id", 1, 1000, 1, "2026-10")).await;
    let saved = add(&app, &budget("category_id", 1, 800, 1, "2026-10")).await;
    assert_eq!(saved["cap_warning"], Value::Null);
    // A quarterly budget doesn't count toward the monthly cap.
    let saved = add(&app, &budget("category_id", 2, 5000, 3, "2026-10")).await;
    assert_eq!(saved["cap_warning"], Value::Null);

    let warning = |month: &str, categories: i64| {
        json!({
            "group_id": 1,
            "month": month,
            "group_target_minor": 1000,
            "categories_target_minor": categories,
        })
    };
    let saved = change(&app, 2, "this_window", "2026-12", 1100).await;
    assert_eq!(saved["cap_warning"], warning("2026-12", 1100));
    assert_eq!(listed(&app, "2026-11").await["cap_warnings"], json!([]));
    assert_eq!(
        listed(&app, "2026-12").await["cap_warnings"],
        json!([warning("2026-12", 1100)])
    );

    // Removing the budget that caused it clears it.
    let (status, _) = call(&app, "DELETE", "/api/v1/budgets/2", &json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(listed(&app, "2026-10").await["cap_warnings"], json!([]));
}

#[tokio::test]
async fn a_category_with_a_budget_stays_put_until_it_is_removed() {
    let app = stocked().await;
    add(&app, &budget("category_id", 1, 400, 1, "2026-10")).await;
    let refused = |(status, body): (StatusCode, Value)| {
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"]["code"], "category_budgeted");
    };
    refused(call(&app, "DELETE", "/api/v1/categories/1", &json!({})).await);
    let order = json!({ "groups": [
        { "id": 1, "categories": [2] },
        { "id": 2, "categories": [3, 1] },
    ]});
    refused(call(&app, "PUT", "/api/v1/categories/order", &order).await);

    let (status, _) = call(&app, "DELETE", "/api/v1/budgets/1", &json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = call(&app, "DELETE", "/api/v1/categories/1", &json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(listed(&app, "2026-10").await["budgets"], json!([]));
}

#[tokio::test]
async fn a_group_with_a_budget_is_kept_until_it_is_removed() {
    let app = stocked().await;
    sqlx::raw_sql("INSERT INTO category_groups (id, name, sort_order) VALUES (3, 'Empty', 2)")
        .execute(&app.pool)
        .await
        .unwrap();
    add(&app, &budget("group_id", 3, 400, 1, "2026-10")).await;
    let (status, body) = call(&app, "DELETE", "/api/v1/category-groups/3", &json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "category_budgeted");

    let (status, _) = call(&app, "DELETE", "/api/v1/budgets/1", &json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = call(&app, "DELETE", "/api/v1/category-groups/3", &json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
}

#[tokio::test]
async fn a_save_warns_of_the_first_later_month_over_the_cap() {
    let app = stocked().await;
    add(&app, &budget("category_id", 1, 800, 1, "2026-10")).await;
    // The cap starts before the category's budget does.
    let saved = add(&app, &budget("group_id", 1, 500, 1, "2026-01")).await;
    assert_eq!(saved["cap_warning"]["month"], "2026-10");
    assert_eq!(saved["cap_warning"]["categories_target_minor"], 800);

    // From now on reaches a later override of the category's.
    change(&app, 1, "from_now_on", "2026-10", 400).await;
    change(&app, 1, "this_window", "2027-03", 900).await;
    let saved = change(&app, 2, "from_now_on", "2026-02", 600).await;
    assert_eq!(saved["cap_warning"]["month"], "2027-03");
    // One window's change is judged on that window alone.
    let saved = change(&app, 2, "this_window", "2026-02", 100).await;
    assert_eq!(saved["cap_warning"], Value::Null);
}

#[tokio::test]
async fn the_month_after_an_override_is_judged_too() {
    let app = stocked().await;
    add(&app, &budget("group_id", 1, 500, 1, "2026-10")).await;
    change(&app, 1, "this_window", "2026-10", 1000).await;
    let saved = add(&app, &budget("category_id", 1, 800, 1, "2026-10")).await;
    assert_eq!(saved["cap_warning"]["month"], "2026-11");
}

/// Each listed budget's target in `month`.
async fn all_targets(app: &App, month: &str) -> Vec<Value> {
    let body = listed(app, month).await;
    let budgets = body["budgets"].as_array().unwrap();
    budgets.iter().map(|b| b["target_minor"].clone()).collect()
}

#[tokio::test]
async fn where_two_budgets_cover_a_month_only_the_newest_has_a_window() {
    let app = stocked().await;
    add(&app, &budget("category_id", 1, 400, 1, "2026-09")).await;
    let (status, _) = call(&app, "DELETE", "/api/v1/budgets/1", &json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    add(&app, &budget("category_id", 1, 700, 1, "2026-10")).await;
    assert_eq!(
        all_targets(&app, "2026-09").await,
        [json!(400), Value::Null]
    );
    assert_eq!(
        all_targets(&app, "2026-10").await,
        [Value::Null, json!(700)]
    );

    // One removed before it started has no window, so it hides nothing.
    let (status, _) = call(&app, "DELETE", "/api/v1/budgets/2", &json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    add(&app, &budget("category_id", 1, 900, 1, "2027-01")).await;
    let (status, _) = call(&app, "DELETE", "/api/v1/budgets/3", &json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        all_targets(&app, "2026-10").await,
        [Value::Null, json!(700), Value::Null]
    );
}

#[tokio::test]
async fn a_removed_budget_of_a_category_now_in_income_has_no_window() {
    let app = stocked().await;
    add(&app, &budget("category_id", 1, 400, 1, "2026-10")).await;
    let order = json!({ "groups": [
        { "id": 1, "categories": [2] },
        { "id": 2, "categories": [3, 1] },
    ]});
    let (status, body) = call(&app, "PUT", "/api/v1/categories/order", &order).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        body["error"]["message"],
        "Gas has a budget, so it can't move to an income group. Remove the budget first."
    );
    let (status, _) = call(&app, "DELETE", "/api/v1/budgets/1", &json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = call(&app, "PUT", "/api/v1/categories/order", &order).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(all_targets(&app, "2026-10").await, [Value::Null]);
}

#[tokio::test]
async fn a_one_time_budget_is_warned_about_its_own_window_only() {
    let app = stocked().await;
    add(&app, &budget("group_id", 1, 1000, 1, "2026-10")).await;
    add(&app, &budget("category_id", 2, 400, 1, "2026-10")).await;
    change(&app, 2, "this_window", "2027-03", 1200).await;
    let mut once = budget("category_id", 1, 100, 1, "2026-10");
    once["repeats"] = json!(false);
    assert_eq!(add(&app, &once).await["cap_warning"], Value::Null);
    let saved = change(&app, 3, "from_now_on", "2026-10", 200).await;
    assert_eq!(saved["cap_warning"], Value::Null);
}
