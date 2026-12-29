//! Budget vs. actual through the API: what counts as spent, and that nothing is lost or counted
//! twice.

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::budgets::{add, budget, call, change};
use super::{App, set_up};

/// Spending groups `Everyday` (1) with `Gas` (1), `Food` (2) and `Water` (3); `Fun` (2) with
/// `Games` (4) and `Books` (5); `Trips` (3) with `Hotels` (6) and `Trains` (7); and `Pay` (4,
/// income) with `Salary` (8). Accounts 1 and 2 are budgeted, 3 is tracking. The app's clock reads
/// 28 October 2026.
async fn stocked() -> App {
    let app = set_up().await;
    run(
        &app,
        "INSERT INTO category_groups (id, name, kind, icon, sort_order) VALUES
           (1, 'Everyday', 'expense', 'car', 0), (2, 'Fun', 'expense', NULL, 1),
           (3, 'Trips', 'expense', NULL, 2), (4, 'Pay', 'income', NULL, 3);
         INSERT INTO categories (id, group_id, name, sort_order) VALUES
           (1, 1, 'Gas', 0), (2, 1, 'Food', 1), (3, 1, 'Water', 2), (4, 2, 'Games', 0),
           (5, 2, 'Books', 1), (6, 3, 'Hotels', 0), (7, 3, 'Trains', 1), (8, 4, 'Salary', 0);
         INSERT INTO accounts (id, name, type, role) VALUES
           (1, 'Checking', 'checking', 'budgeted'), (2, 'Card', 'credit_card', 'budgeted'),
           (3, 'Rainy day', 'savings', 'tracking');",
    )
    .await;
    app
}

async fn run(app: &App, sql: &'static str) {
    sqlx::raw_sql(sql).execute(&app.pool).await.unwrap();
}

/// A posted row on account 1; returns its id.
async fn row(app: &App, date: &str, category: Option<i64>, amount: i64) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO transactions (account_id, date, amount_minor, category_id, raw_description,
                                   source, dedupe_key)
         VALUES (1, ?, ?, ?, 'ROW', 'import', hex(randomblob(8))) RETURNING id",
    )
    .bind(date)
    .bind(amount)
    .bind(category)
    .fetch_one(&app.pool)
    .await
    .unwrap()
}

/// The month's actuals, checked to add up to every expense and uncategorized line in it.
async fn actuals(app: &App, month: &str) -> Value {
    let uri = format!("/api/v1/budgets/actuals?month={month}");
    let (status, body) = call(app, "GET", &uri, &Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let lines: i64 = sqlx::query_scalar(
        "SELECT coalesce(-sum(l.amount_minor), 0) FROM v_category_lines l
         LEFT JOIN categories c ON c.id = l.category_id
         LEFT JOIN category_groups g ON g.id = c.group_id
         WHERE l.date LIKE ? || '-%' AND (g.kind = 'expense' OR l.category_id IS NULL)",
    )
    .bind(month)
    .fetch_one(&app.pool)
    .await
    .unwrap();
    let parts = [
        body["total"]["spent_minor"].as_i64().unwrap_or(0),
        body["not_budgeted_minor"].as_i64().unwrap(),
        body["multi_month_minor"].as_i64().unwrap(),
        body["uncategorized_minor"].as_i64().unwrap(),
    ];
    assert_eq!(parts.iter().sum::<i64>(), lines, "{month}: {body}");
    body
}

/// `[target, spent]` of a budget's or the total's progress.
fn figures(progress: &Value) -> Value {
    json!([progress["target_minor"], progress["spent_minor"]])
}

#[tokio::test]
async fn a_month_comes_back_whole() {
    let app = stocked().await;
    add(&app, &budget("group_id", 1, 1000, 1, "2026-10")).await;
    add(&app, &budget("category_id", 1, 300, 1, "2026-10")).await;
    add(&app, &budget("category_id", 3, 900, 3, "2026-09")).await;
    row(&app, "2026-10-01", Some(1), -280).await;
    row(&app, "2026-10-31", Some(2), -400).await;
    row(&app, "2026-09-30", Some(3), -500).await;
    row(&app, "2026-10-05", Some(3), -450).await;
    row(&app, "2026-10-05", Some(5), -30).await;
    row(&app, "2026-10-06", None, -7).await;
    row(&app, "2026-10-06", Some(8), 9000).await;

    let october = json!({ "first": "2026-10", "last": "2026-10" });
    let share = 28.0 / 31.0;
    let total = json!({
        "window": october, "target_minor": 1000, "spent_minor": 680,
        "elapsed_share": share, "status": "on_track", "color": "accent",
    });
    let empty = |id: i64, name: &str, spent: i64| {
        json!({
            "group_id": id, "name": name, "icon": null, "hidden": false,
            "month_spent_minor": spent, "budget": null, "categories": [],
        })
    };
    let expected = json!({
        "month": "2026-10",
        "groups": [
            {
                "group_id": 1, "name": "Everyday", "icon": "car", "hidden": false,
                "month_spent_minor": 680,
                "budget": { "budget_id": 1, "period_months": 1, "progress": total },
                "categories": [
                    {
                        "category_id": 1, "name": "Gas", "hidden": false,
                        "budget": { "budget_id": 2, "period_months": 1, "progress": {
                            "window": october, "target_minor": 300, "spent_minor": 280,
                            "elapsed_share": share, "status": "on_track", "color": "near_limit",
                        }},
                    },
                    {
                        "category_id": 3, "name": "Water", "hidden": false,
                        "budget": { "budget_id": 3, "period_months": 3, "progress": {
                            "window": { "first": "2026-09", "last": "2026-11" },
                            "target_minor": 900, "spent_minor": 950,
                            "elapsed_share": 58.0 / 91.0, "status": "over", "color": "over",
                        }},
                    },
                ],
            },
            empty(2, "Fun", 30),
            empty(3, "Trips", 0),
        ],
        "total": total,
        "not_budgeted_minor": 30,
        "multi_month_minor": 450,
        "uncategorized_minor": 7,
    });
    // Through text, as the response went: reading a share back can round its last digit.
    let expected: Value = serde_json::from_str(&expected.to_string()).unwrap();
    assert_eq!(actuals(&app, "2026-10").await, expected);
    // Without a month, it's the household's current one.
    let uri = "/api/v1/budgets/actuals";
    let (_, current) = call(&app, "GET", uri, &Value::Null).await;
    assert_eq!(current, expected);

    let (status, body) = call(&app, "GET", &format!("{uri}?month=soon"), &Value::Null).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_filter");
}

#[tokio::test]
async fn only_spending_lines_count_each_in_its_own_category() {
    let app = stocked().await;
    for category in [1, 2] {
        add(&app, &budget("category_id", category, 1000, 1, "2026-10")).await;
    }
    let gas = async || {
        let body = actuals(&app, "2026-10").await;
        body["groups"][0]["categories"][0]["budget"]["progress"]["spent_minor"].clone()
    };
    row(&app, "2026-10-02", Some(1), -500).await;
    assert_eq!(gas().await, 500);

    // A split counts in its lines' categories, not its row's.
    let split = row(&app, "2026-10-03", None, -100).await;
    sqlx::query(
        "INSERT INTO transaction_splits (transaction_id, category_id, amount_minor)
         VALUES (?1, 1, -60), (?1, 2, -40)",
    )
    .bind(split)
    .execute(&app.pool)
    .await
    .unwrap();
    assert_eq!(gas().await, 560);

    // A refund reduces spending.
    row(&app, "2026-10-04", Some(1), 50).await;
    assert_eq!(gas().await, 510);

    let update = async |sql: &'static str, id: i64| {
        sqlx::query(sql).bind(id).execute(&app.pool).await.unwrap();
    };
    // A pending row counts.
    let pending = row(&app, "2026-10-05", Some(1), -5).await;
    let sql = "UPDATE transactions SET status = 'pending' WHERE id = ?";
    update(sql, pending).await;
    assert_eq!(gas().await, 515);

    // An excluded row and one on a tracking account don't.
    let excluded = row(&app, "2026-10-06", Some(1), -1000).await;
    let sql = "UPDATE transactions SET exclude_from_budget = 1 WHERE id = ?";
    update(sql, excluded).await;
    let tracked = row(&app, "2026-10-07", Some(1), -2000).await;
    let sql = "UPDATE transactions SET account_id = 3 WHERE id = ?";
    update(sql, tracked).await;
    assert_eq!(gas().await, 515);

    // Neither a transfer's leg nor a Transfer candidate's counts, even as uncategorized.
    let leg = row(&app, "2026-10-08", None, -3000).await;
    let sql = "INSERT INTO transfers (from_account_id, to_account_id, from_txn_id, matched_by)
               VALUES (1, 3, ?, 'manual')";
    update(sql, leg).await;
    let candidate = row(&app, "2026-10-09", None, -4000).await;
    let sql =
        "INSERT INTO transfers (from_account_id, to_account_id, from_txn_id, matched_by, state)
         VALUES (1, 2, ?, 'auto', 'suggested')";
    update(sql, candidate).await;
    assert_eq!(gas().await, 515);

    // An uncategorized row is its own line, in no group.
    row(&app, "2026-10-10", None, -8).await;
    let body = actuals(&app, "2026-10").await;
    assert_eq!(body["uncategorized_minor"], 8);
    assert_eq!(body["groups"][0]["month_spent_minor"], 555);
    assert_eq!(body["not_budgeted_minor"], 0);
    assert_eq!(figures(&body["total"]), json!([2000, 555]));
}

#[tokio::test]
async fn a_multi_month_category_counts_in_its_own_window_only() {
    let app = stocked().await;
    add(&app, &budget("group_id", 1, 1000, 1, "2026-01")).await;
    add(&app, &budget("category_id", 3, 900, 3, "2026-09")).await;
    // The day before the window, its first and last days, and the day after.
    for (date, amount) in [
        ("2026-08-31", -1),
        ("2026-09-01", -20),
        ("2026-11-30", -300),
        ("2026-12-01", -4000),
    ] {
        row(&app, date, Some(3), amount).await;
    }
    row(&app, "2026-11-02", Some(1), -50).await;
    for month in ["2026-09", "2026-10", "2026-11"] {
        let body = actuals(&app, month).await;
        let water = &body["groups"][0]["categories"][0]["budget"]["progress"];
        assert_eq!(figures(water), json!([900, 320]), "{month}");
    }
    let body = actuals(&app, "2026-11").await;
    assert_eq!(body["groups"][0]["month_spent_minor"], 50);
    assert_eq!(body["multi_month_minor"], 300);
    assert_eq!(figures(&body["total"]), json!([1000, 50]));

    // Before its budget started, Water counts in the group like any other category.
    let body = actuals(&app, "2026-08").await;
    assert_eq!(body["groups"][0]["categories"], json!([]));
    assert_eq!(figures(&body["total"]), json!([1000, 1]));
}

#[tokio::test]
async fn the_total_takes_each_line_and_target_once() {
    let app = stocked().await;
    // Everyday: a monthly cap over a monthly limit. Fun: a limit without a cap. Trips: a quarterly
    // cap over a monthly limit.
    add(&app, &budget("group_id", 1, 1000, 1, "2026-10")).await;
    add(&app, &budget("category_id", 1, 300, 1, "2026-10")).await;
    add(&app, &budget("category_id", 4, 40, 1, "2026-10")).await;
    add(&app, &budget("group_id", 3, 5000, 3, "2026-08")).await;
    add(&app, &budget("category_id", 7, 70, 1, "2026-10")).await;
    for category in 1..=7 {
        row(&app, "2026-10-15", Some(category), -(1 << category)).await;
    }
    row(&app, "2026-08-15", Some(6), -1000).await;

    let body = actuals(&app, "2026-10").await;
    // Everyday's three categories, Games and Trains.
    let spent = 2 + 4 + 8 + 16 + 128;
    assert_eq!(figures(&body["total"]), json!([1000 + 40 + 70, spent]));
    assert_eq!(body["not_budgeted_minor"], 32);
    // Only the quarterly cap covers Hotels. The cap takes in Trains too.
    assert_eq!(body["multi_month_minor"], 64);
    let trips = &body["groups"][2];
    assert_eq!(trips["month_spent_minor"], 64 + 128);
    let cap = &trips["budget"]["progress"];
    assert_eq!(figures(cap), json!([5000, 1000 + 64 + 128]));

    // A month before every budget: all of it is unbudgeted, and there's nothing to compare.
    row(&app, "2026-07-15", Some(1), -9).await;
    let body = actuals(&app, "2026-07").await;
    assert_eq!(body["total"], Value::Null);
    assert_eq!(body["not_budgeted_minor"], 9);
}

#[tokio::test]
async fn a_multi_month_cap_takes_in_its_multi_month_categories() {
    let app = stocked().await;
    add(&app, &budget("group_id", 3, 5000, 6, "2026-07")).await;
    add(&app, &budget("category_id", 6, 900, 3, "2026-10")).await;
    row(&app, "2026-08-15", Some(6), -100).await;
    row(&app, "2026-10-15", Some(6), -20).await;
    row(&app, "2026-10-15", Some(7), -3).await;
    // Another budget's longer window brings in nothing from outside the cap's.
    add(&app, &budget("category_id", 5, 60, 12, "2026-01")).await;
    row(&app, "2026-06-30", Some(6), -4000).await;
    row(&app, "2026-10-15", Some(5), -500).await;
    let body = actuals(&app, "2026-10").await;
    let trips = &body["groups"][2];
    assert_eq!(
        figures(&trips["budget"]["progress"]),
        json!([5000, 100 + 20 + 3])
    );
    assert_eq!(trips["month_spent_minor"], 3);
    // Books has a yearly limit in a group without a cap: that's budgeted all the same.
    assert_eq!(body["multi_month_minor"], 23 + 500);
    assert_eq!(body["not_budgeted_minor"], 0);
    assert_eq!(body["total"], Value::Null);
}

#[tokio::test]
async fn hidden_categories_and_groups_still_count() {
    let app = stocked().await;
    add(&app, &budget("group_id", 1, 1000, 1, "2026-10")).await;
    add(&app, &budget("category_id", 2, 100, 1, "2026-10")).await;
    run(
        &app,
        "UPDATE categories SET hidden = 1 WHERE id IN (1, 2);
         UPDATE category_groups SET hidden = 1 WHERE id = 2;",
    )
    .await;
    row(&app, "2026-10-01", Some(1), -10).await;
    row(&app, "2026-10-01", Some(2), -20).await;
    row(&app, "2026-10-01", Some(4), -5).await;
    let body = actuals(&app, "2026-10").await;
    assert_eq!(figures(&body["total"]), json!([1000, 30]));
    assert_eq!(body["groups"][0]["categories"][0]["hidden"], true);
    assert_eq!(body["groups"][1]["hidden"], true);
    assert_eq!(body["groups"][1]["month_spent_minor"], 5);
    assert_eq!(body["not_budgeted_minor"], 5);
}

#[tokio::test]
async fn past_months_use_the_targets_they_had() {
    let app = stocked().await;
    add(&app, &budget("category_id", 1, 400, 1, "2026-07")).await;
    change(&app, 1, "this_window", "2026-08", 600).await;
    change(&app, 1, "from_now_on", "2026-09", 500).await;
    // Removed, and replaced from October on.
    let (status, _) = call(&app, "DELETE", "/api/v1/budgets/1", &json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    add(&app, &budget("category_id", 1, 800, 1, "2026-10")).await;
    for month in ["2026-07", "2026-08", "2026-09", "2026-10", "2026-11"] {
        row(&app, &format!("{month}-10"), Some(1), -450).await;
    }

    for (month, target, share, status) in [
        ("2026-07", 400, Some(1.0), "over"),
        ("2026-08", 600, Some(1.0), "on_track"),
        ("2026-09", 500, Some(1.0), "on_track"),
        ("2026-10", 800, None, "on_track"),
        // Not started: any spending is ahead.
        ("2026-11", 800, Some(0.0), "ahead_of_pace"),
    ] {
        let body = actuals(&app, month).await;
        let progress = &body["groups"][0]["categories"][0]["budget"]["progress"];
        assert_eq!(figures(progress), json!([target, 450]), "{month}");
        assert_eq!(progress["status"], status, "{month}");
        if let Some(share) = share {
            assert_eq!(progress["elapsed_share"], share, "{month}");
        }
        assert_eq!(figures(&body["total"]), json!([target, 450]), "{month}");
    }
}

#[tokio::test]
async fn a_removed_budget_whose_category_is_now_income_counts_nowhere() {
    let app = stocked().await;
    add(&app, &budget("category_id", 1, 400, 1, "2026-10")).await;
    let (status, _) = call(&app, "DELETE", "/api/v1/budgets/1", &json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    row(&app, "2026-10-01", Some(1), -10).await;
    run(&app, "UPDATE categories SET group_id = 4 WHERE id = 1").await;
    let body = actuals(&app, "2026-10").await;
    assert_eq!(body["total"], Value::Null);
    assert_eq!(body["not_budgeted_minor"], 0);
}

/// The ids `GET /api/v1/transactions` lists for `query`, oldest first.
async fn listed(app: &App, query: &str) -> Vec<i64> {
    let uri = format!("/api/v1/transactions?{query}");
    let (status, body) = call(app, "GET", &uri, &Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut ids: Vec<i64> = body["transactions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_i64().unwrap())
        .collect();
    ids.sort_unstable();
    ids
}

/// The Budget screen's spent amounts open these lists, so each holds the rows with a line in its
/// figure and no others.
#[tokio::test]
async fn the_list_behind_a_spent_figure_has_the_rows_that_count_in_it() {
    let app = stocked().await;
    let gas = row(&app, "2026-10-01", Some(1), -100).await;
    let food = row(&app, "2026-10-02", Some(2), -200).await;
    let water = row(&app, "2026-10-03", Some(3), -300).await;
    let split = row(&app, "2026-10-04", None, -90).await;
    let water_and_game = row(&app, "2026-10-05", None, -70).await;
    run(
        &app,
        "INSERT INTO transaction_splits (transaction_id, category_id, amount_minor) VALUES
           (4, 2, -40), (4, 4, -50), (5, 3, -30), (5, 4, -40);",
    )
    .await;
    let uncategorized = row(&app, "2026-10-06", None, -7).await;
    let excluded = row(&app, "2026-10-07", Some(1), -1000).await;
    let tracked = row(&app, "2026-10-08", Some(1), -1000).await;
    let leg = row(&app, "2026-10-09", Some(1), -1000).await;
    let partner = row(&app, "2026-10-09", None, 1000).await;
    sqlx::query("UPDATE transactions SET exclude_from_budget = 1 WHERE id = ?")
        .bind(excluded)
        .execute(&app.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE transactions SET account_id = 3 WHERE id = ?")
        .bind(tracked)
        .execute(&app.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE transactions SET account_id = 2 WHERE id = ?")
        .bind(partner)
        .execute(&app.pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO transfers
           (from_txn_id, to_txn_id, from_account_id, to_account_id, state, matched_by)
         VALUES (?, ?, 1, 2, 'suggested', 'auto')",
    )
    .bind(leg)
    .bind(partner)
    .execute(&app.pool)
    .await
    .unwrap();

    let october = "from=2026-10-01&to=2026-10-31&counted=true";
    // Without `counted`, the category's list keeps what the budgets leave out.
    assert_eq!(
        listed(&app, "category=1").await,
        [gas, excluded, tracked, leg]
    );
    assert_eq!(listed(&app, &format!("category=1&{october}")).await, [gas]);
    assert_eq!(
        listed(&app, &format!("group=1&{october}")).await,
        [gas, food, water, split, water_and_game]
    );
    // Water left out, as under a monthly cap: a split row stays only for its other lines.
    assert_eq!(
        listed(&app, &format!("group=1&except=3&{october}")).await,
        [gas, food, split]
    );
    assert_eq!(
        listed(&app, &format!("group=2&{october}")).await,
        [split, water_and_game]
    );
    assert_eq!(
        listed(&app, &format!("category=uncategorized&{october}")).await,
        [uncategorized]
    );
    assert_eq!(
        listed(&app, "group=1&except=1,2,3").await,
        Vec::<i64>::new()
    );
}

#[tokio::test]
async fn group_filters_that_cannot_be_read_are_refused() {
    let app = stocked().await;
    for query in [
        "group=x",
        "except=1",
        "group=1&except=",
        "group=1&except=1,x",
        "counted=yes",
    ] {
        let uri = format!("/api/v1/transactions?{query}");
        let (status, body) = call(&app, "GET", &uri, &Value::Null).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}: {body}");
        assert_eq!(body["error"]["code"], "invalid_filter", "{query}");
    }
}
