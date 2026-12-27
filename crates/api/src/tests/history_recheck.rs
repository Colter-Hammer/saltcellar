//! The history re-check through the API.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};

use super::{App, send, set_up, with};

/// Four Gas rows of a payee and, before them, a Food one.
pub(super) async fn a_slip(app: &App) {
    sqlx::raw_sql(
        "INSERT INTO payees (id, name) VALUES (901, 'Demo Station');
         INSERT INTO category_groups (id, name) VALUES (901, 'Trips');
         INSERT INTO categories (id, group_id, name) VALUES (901, 901, 'Gas'), (902, 901, 'Food');
         INSERT INTO accounts (id, name, type, role) VALUES (901, 'Demo Till', 'cash', 'budgeted');
         INSERT INTO transactions (id, account_id, date, amount_minor, payee_id, raw_description,
             category_id, categorized_by, source, dedupe_key)
           VALUES (901, 901, '2026-01-01', -700, 901, 'DEMO', 902, 'user', 'import', 'a'),
                  (902, 901, '2026-01-02', -500, 901, 'DEMO', 901, 'user', 'import', 'b'),
                  (903, 901, '2026-01-03', -500, 901, 'DEMO', 901, 'user', 'import', 'c'),
                  (904, 901, '2026-01-04', -500, 901, 'DEMO', 901, 'user', 'import', 'd'),
                  (905, 901, '2026-01-05', -500, 901, 'DEMO', 901, 'user', 'import', 'e');",
    )
    .execute(&app.pool)
    .await
    .unwrap();
}

async fn payees(app: &App) -> Value {
    let request = Request::get("/api/v1/history-recheck")
        .body(Body::empty())
        .unwrap();
    let (status, body) = send(app.router.clone(), with(&app.cookie, request)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["payees"].clone()
}

#[tokio::test]
async fn it_lists_payees_with_likely_slips() {
    let app = set_up().await;
    assert_eq!(payees(&app).await, json!([]));
    a_slip(&app).await;
    assert_eq!(
        payees(&app).await,
        json!([{
            "payee_id": 901,
            "payee": "Demo Station",
            "usual_category_id": 901,
            "usual_rows": 4,
            "categorized_rows": 5,
            "flagged": [
                { "id": 901, "date": "2026-01-01", "amount_minor": -700, "category_id": 902 },
            ],
        }])
    );
}

async fn post(app: &App, action: &str, body: &Value) -> (StatusCode, Value) {
    let request = Request::post(format!("/api/v1/history-recheck/{action}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    send(app.router.clone(), with(&app.cookie, request)).await
}

#[tokio::test]
async fn a_slip_is_fixed_or_kept_once() {
    let app = set_up().await;
    a_slip(&app).await;
    let rows = json!([{ "id": 901, "category_id": 902 }]);
    let fix = json!({ "category_id": 901, "rows": rows });
    let (status, body) = post(&app, "fix", &fix).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(payees(&app).await, json!([]));
    for (action, body) in [("fix", &fix), ("keep", &json!({ "rows": rows }))] {
        let (status, refused) = post(&app, action, body).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(refused["error"]["code"], "recheck_changed");
    }

    sqlx::query("UPDATE transactions SET category_id = 902 WHERE id = 901")
        .execute(&app.pool)
        .await
        .unwrap();
    assert_eq!(payees(&app).await.as_array().unwrap().len(), 1);
    let (status, body) = post(&app, "keep", &json!({ "rows": rows })).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(payees(&app).await, json!([]));
}
