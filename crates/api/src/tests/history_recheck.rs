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
