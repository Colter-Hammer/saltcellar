//! Settings › Rules & payees through the API: the rules.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use serde_json::{Value, json};

use super::{App, send, set_up, with};

async fn call(app: &App, method: &str, uri: &str, body: &Value) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    send(app.router.clone(), with(&app.cookie, request)).await
}

async fn listed(app: &App) -> Value {
    let (status, body) = call(app, "GET", "/api/v1/rules", &Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    body["rules"].clone()
}

/// An install with a payee, a category, a tag and an account, each with id 1.
async fn stocked() -> App {
    let app = set_up().await;
    sqlx::raw_sql(
        "INSERT INTO payees (id, name) VALUES (1, 'Demo Shop');
         INSERT INTO category_groups (id, name) VALUES (1, 'Everyday');
         INSERT INTO categories (id, group_id, name) VALUES (1, 1, 'Gas');
         INSERT INTO tags (id, name) VALUES (1, 'trip');
         INSERT INTO accounts (id, name, type, role) VALUES (1, 'Checking', 'checking', 'budgeted');",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    app
}

fn gas() -> Value {
    json!({
        "name": "Fuel",
        "conditions": [{ "type": "payee_is", "payee_id": 1 }],
        "actions": [{ "type": "set_category", "category_id": 1 }],
    })
}

async fn add(app: &App, rule: &Value) -> i64 {
    let (status, body) = call(app, "POST", "/api/v1/rules", rule).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_i64().unwrap()
}

#[tokio::test]
async fn a_rule_is_added_and_listed_with_every_kind_of_part() {
    let app = stocked().await;
    assert_eq!(listed(&app).await, json!([]));
    let conditions = json!([
        { "type": "payee_is", "payee_id": 1 },
        { "type": "description_contains", "text": "shop" },
        { "type": "description_matches", "pattern": "^demo\\s" },
        { "type": "amount_is", "amount_minor": -500 },
        { "type": "amount_between", "from_minor": -900, "to_minor": -100 },
        { "type": "money_in" },
        { "type": "money_out" },
        { "type": "account_is", "account_id": 1 },
        { "type": "bank_category_is", "text": "Gas" },
        { "type": "bank_category_contains", "text": "fuel" },
    ]);
    let mut ids = Vec::new();
    for outcome in [
        json!({ "type": "set_category", "category_id": 1 }),
        json!({ "type": "send_to_review" }),
        json!({ "type": "mark_transfer_to", "account_id": 1 }),
    ] {
        let actions = json!([
            outcome,
            { "type": "rename_payee", "payee_id": 1 },
            { "type": "add_tag", "tag_id": 1 },
        ]);
        let mut rule = json!({ "name": " Fuel ", "conditions": conditions, "actions": actions });
        let id = add(&app, &rule).await;
        rule["id"] = json!(id);
        rule["name"] = json!("Fuel");
        rule["enabled"] = json!(true);
        ids.push(rule);
    }
    assert_eq!(listed(&app).await, json!(ids));
    let made_by: i64 = sqlx::query_scalar("SELECT created_by FROM rules LIMIT 1")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(made_by, 1);
}

#[tokio::test]
async fn rules_are_listed_in_the_order_they_re_tried() {
    let app = stocked().await;
    let broad = add(&app, &gas()).await;
    let mut rule = gas();
    rule["conditions"] = json!([{ "type": "payee_is", "payee_id": 1 }, { "type": "money_out" }]);
    let narrow = add(&app, &rule).await;
    let rules = listed(&app).await;
    assert_eq!(
        [&rules[0]["id"], &rules[1]["id"]],
        [&json!(narrow), &json!(broad)]
    );
}

#[tokio::test]
async fn a_rule_is_changed_disabled_enabled_and_deleted() {
    let app = stocked().await;
    let id = add(&app, &gas()).await;
    let uri = format!("/api/v1/rules/{id}");
    let toggle = async |enabled: bool| {
        let body = json!({ "enabled": enabled });
        let (status, _) = call(&app, "PUT", &format!("{uri}/enabled"), &body).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    };
    toggle(false).await;
    let mut changed = json!({
        "name": "Look",
        "conditions": [{ "type": "money_in" }],
        "actions": [{ "type": "send_to_review" }],
    });
    let (status, _) = call(&app, "PUT", &uri, &changed).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    changed["id"] = json!(id);
    changed["enabled"] = json!(false);
    assert_eq!(
        listed(&app).await,
        json!([changed]),
        "a change leaves it off"
    );
    toggle(true).await;
    assert_eq!(listed(&app).await[0]["enabled"], true);

    let (status, _) = call(&app, "DELETE", &uri, &Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(listed(&app).await, json!([]));
    for (method, uri, body) in [
        ("DELETE", uri.clone(), Value::Null),
        ("PUT", uri.clone(), gas()),
        ("PUT", format!("{uri}/enabled"), json!({ "enabled": true })),
    ] {
        let (status, body) = call(&app, method, &uri, &body).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri}");
        assert_eq!(body["error"]["code"], "not_found");
    }
}

#[tokio::test]
async fn a_rule_that_makes_no_sense_is_refused() {
    let app = stocked().await;
    let id = add(&app, &gas()).await;
    let before = listed(&app).await;
    let gas_action = json!({ "type": "set_category", "category_id": 1 });
    for (field, value, message) in [
        ("name", json!(" "), "Enter a name."),
        ("conditions", json!([]), "Add a condition."),
        (
            "conditions",
            json!([{ "type": "description_contains", "text": " " }]),
            "Enter the text to look for.",
        ),
        (
            "conditions",
            json!([{ "type": "description_matches", "pattern": "" }]),
            "Enter a pattern.",
        ),
        (
            "conditions",
            json!([{ "type": "description_matches", "pattern": "x".repeat(201) }]),
            "That pattern is too long.",
        ),
        (
            "conditions",
            json!([{ "type": "description_matches", "pattern": "(" }]),
            "That pattern isn't one the app can use: check its brackets and symbols.",
        ),
        (
            "conditions",
            json!([{ "type": "payee_is", "payee_id": 9 }]),
            "There's no such payee.",
        ),
        (
            "conditions",
            json!([{ "type": "account_is", "account_id": 9 }]),
            "There's no such account.",
        ),
        ("actions", json!([]), "Add an action."),
        (
            "actions",
            json!([gas_action, { "type": "send_to_review" }]),
            "Choose one of a category, Review and a transfer.",
        ),
        (
            "actions",
            json!([{ "type": "set_category", "category_id": 9 }]),
            "There's no such category.",
        ),
        (
            "actions",
            json!([{ "type": "rename_payee", "payee_id": 9 }]),
            "There's no such payee.",
        ),
        (
            "actions",
            json!([{ "type": "add_tag", "tag_id": 9 }]),
            "There's no such tag.",
        ),
        (
            "actions",
            json!([{ "type": "mark_transfer_to", "account_id": 9 }]),
            "There's no such account.",
        ),
    ] {
        let mut rule = gas();
        rule[field] = value;
        for (method, uri) in [
            ("POST", "/api/v1/rules".to_owned()),
            ("PUT", format!("/api/v1/rules/{id}")),
        ] {
            let (status, body) = call(&app, method, &uri, &rule).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{rule}");
            assert_eq!(body["error"]["fields"], json!({ field: message }));
        }
    }
    let mut odd = gas();
    odd["actions"] = json!([{ "type": "split" }]);
    let (status, _) = call(&app, "POST", "/api/v1/rules", &odd).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(listed(&app).await, before);
}

#[tokio::test]
async fn past_transactions_are_counted_then_changed() {
    let app = stocked().await;
    sqlx::raw_sql(
        "INSERT INTO transactions (account_id, date, amount_minor, payee_id, raw_description,
             category_id, categorized_by, source, dedupe_key) VALUES
           (1, '2026-01-01', -1, 1, 'A', NULL, NULL, 'import', 'a'),
           (1, '2026-01-02', -2, 1, 'B', NULL, NULL, 'import', 'b'),
           (1, '2026-01-03', -3, 1, 'C', 1, 'user', 'import', 'c');",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    let uri = format!("/api/v1/rules/{}/past", add(&app, &gas()).await);
    for (method, transactions) in [("GET", 2), ("GET", 2), ("POST", 2), ("GET", 0), ("POST", 0)] {
        let (status, body) = call(&app, method, &uri, &Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{method}");
        assert_eq!(body, json!({ "transactions": transactions }), "{method}");
    }
    for method in ["GET", "POST"] {
        let (status, body) = call(&app, method, "/api/v1/rules/99/past", &Value::Null).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method}");
        assert_eq!(body["error"]["code"], "not_found");
    }
}

#[tokio::test]
async fn a_suggestion_is_listed_and_accepted_or_dismissed_once() {
    let app = stocked().await;
    sqlx::raw_sql(
        r#"UPDATE payees SET review_mode = 'always';
           INSERT INTO rule_suggestions (trigger, payee_id, conditions, actions) VALUES
             ('repeated_correction', 1, '[{"field":"payee_id","op":"is","value":1}]',
              '[{"set_category":1}]'),
             ('consistent_review_pick', 1, '[{"field":"payee_id","op":"is","value":1}]',
              '[{"set_category":1}]');"#,
    )
    .execute(&app.pool)
    .await
    .unwrap();
    let waiting = async || {
        let (status, body) = call(&app, "GET", "/api/v1/rule-suggestions", &Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        body["suggestions"].clone()
    };
    let suggestion = |id: i64, drops: bool| {
        json!({
            "id": id,
            "payee_id": 1,
            "conditions": gas()["conditions"],
            "actions": gas()["actions"],
            "drops_always_review": drops,
        })
    };
    assert_eq!(
        waiting().await,
        json!([suggestion(1, false), suggestion(2, true)])
    );

    let dismiss = "/api/v1/rule-suggestions/1/dismiss";
    let (status, _) = call(&app, "POST", dismiss, &Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, "POST", dismiss, &Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Dismissing works the payee's suggestions out again, so this one has nothing behind it.
    sqlx::query(
        r"INSERT OR REPLACE INTO rule_suggestions (id, trigger, payee_id, conditions, actions)
           VALUES (2, 'consistent_review_pick', 1, '[]', '[]')",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    let accept = "/api/v1/rule-suggestions/2/accept";
    let mut nameless = gas();
    nameless["name"] = json!(" ");
    let (status, body) = call(&app, "POST", accept, &nameless).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body["error"]["fields"]["name"].is_string());
    let (status, body) = call(&app, "POST", accept, &gas()).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(listed(&app).await[0]["id"], body["id"]);
    assert_eq!(waiting().await, json!([]));
    let (_, payees) = call(&app, "GET", "/api/v1/payees", &Value::Null).await;
    assert_eq!(payees["payees"][0]["review_mode"], "auto");
    let (status, body) = call(&app, "POST", accept, &gas()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        body["error"]["message"],
        "This suggestion isn't waiting anymore."
    );
}
