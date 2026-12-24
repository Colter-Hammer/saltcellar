//! Transfer detection over a fake sync: the strong pair, the weak one and the lone leg of the
//! `card-payment` scenario.

use axum::http::StatusCode;
use serde_json::Value;
use simplefin_fake::Scenario;

use super::sync::{claimed_app, sync_now, track};
use super::{App, get, post, send, with};
use axum::body::Body;
use axum::http::{Request, header};
use serde_json::json;

async fn read(app: &App, uri: &str) -> Value {
    send(app.router.clone(), with(&app.cookie, get(uri)))
        .await
        .1
}

/// `(from, to, state)` of every transfer, its legs by bank id.
async fn transfers(app: &App) -> Vec<(String, String, String)> {
    sqlx::query_as(
        "SELECT f.external_id, t.external_id, tr.state
         FROM transfers tr JOIN transactions f ON f.id = tr.from_txn_id
           JOIN transactions t ON t.id = tr.to_txn_id ORDER BY tr.state",
    )
    .fetch_all(&app.pool)
    .await
    .unwrap()
}

fn found(card_payment: &str) -> [(String, String, String); 2] {
    [
        (card_payment, "TRN-demo-credit-1", "confirmed"),
        ("TRN-demo-pocket-1", "TRN-demo-deposit-1", "suggested"),
    ]
    .map(|(from, to, state)| (from.to_owned(), to.to_owned(), state.to_owned()))
}

#[tokio::test]
async fn a_synced_card_payment_shows_as_a_transfer_and_never_waits_in_review() {
    let (server, app) = claimed_app(Scenario::Steady).await;
    let checking = track(&app, "ACT-demo-checking", false).await;
    track(&app, "ACT-demo-card", false).await;
    track(&app, "ACT-demo-savings", false).await;
    let waiting = read(&app, "/api/v1/review/count").await;

    server.set_scenario(Scenario::CardPayment);
    sync_now(&app).await;
    assert_eq!(transfers(&app).await, found("TRN-demo-cardpay-1"));
    // The five new rows are two pairs and a lone leg: Review has nothing new.
    assert_eq!(read(&app, "/api/v1/review/count").await, waiting);
    let page = read(&app, &format!("/api/v1/transactions?account={checking}")).await;
    let payment = page["transactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["amount_minor"] == -22_900)
        .unwrap();
    assert_eq!(payment["transfer_account"], "Demo Rewards Card");
    assert_eq!(payment["status"], "pending");

    // Posted under a new id: the same row, the same pair.
    server.next_day();
    sync_now(&app).await;
    assert_eq!(transfers(&app).await, found("TRN-demo-cardpay-2"));

    // The lone leg's wait ends with a scheduled sync.
    app.wait(jiff::SignedDuration::from_hours(24 * 6));
    crate::schedule::tick(&app.state).await.unwrap();
    assert_eq!(lone_wait(&app).await, None);
    assert_eq!(
        read(&app, "/api/v1/review/count").await["count"],
        waiting["count"].as_i64().unwrap() + 1
    );

    // And without one, but never in the middle of one.
    sqlx::query(
        "UPDATE transactions SET awaiting_transfer_until = '2026-10-30'
         WHERE external_id = 'TRN-demo-out-1'",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    let syncing = app.state.rows_lock.lock().await;
    crate::schedule::tick(&app.state).await.unwrap();
    assert!(lone_wait(&app).await.is_some());
    drop(syncing);
    crate::schedule::tick(&app.state).await.unwrap();
    assert_eq!(lone_wait(&app).await, None);
}

async fn lone_wait(app: &App) -> Option<String> {
    sqlx::query_scalar(
        "SELECT awaiting_transfer_until FROM transactions WHERE external_id = 'TRN-demo-out-1'",
    )
    .fetch_one(&app.pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn candidates_are_listed_confirmed_rejected_and_unmatched() {
    let (server, app) = claimed_app(Scenario::Steady).await;
    for account in ["ACT-demo-checking", "ACT-demo-card", "ACT-demo-savings"] {
        track(&app, account, false).await;
    }
    server.set_scenario(Scenario::CardPayment);
    sync_now(&app).await;
    let waiting = read(&app, "/api/v1/review/count").await["count"]
        .as_i64()
        .unwrap();

    let list = read(&app, "/api/v1/transfers").await;
    let candidate = &list["candidates"][0];
    assert_eq!(candidate["from"]["amount_minor"], -6_000);
    assert_eq!(candidate["to"]["amount_minor"], 6_000);
    assert_eq!(candidate["mismatch"], false);
    assert_eq!(list["candidates"].as_array().unwrap().len(), 1);
    assert_eq!(list["matched"].as_array().unwrap().len(), 1);

    let act = |transfer: &Value, action: &str| {
        let uri = format!("/api/v1/transfers/{}/{action}", transfer["id"]);
        send(
            app.router.clone(),
            with(&app.cookie, post(&uri, &serde_json::json!({}))),
        )
    };
    let (status, body) = act(candidate, "unmatch").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "transfer_changed");
    assert_eq!(act(candidate, "confirm").await.0, StatusCode::NO_CONTENT);
    assert_eq!(act(candidate, "reject").await.0, StatusCode::CONFLICT);
    let list = read(&app, "/api/v1/transfers").await;
    assert_eq!(list["candidates"], serde_json::json!([]));
    assert_eq!(list["matched"].as_array().unwrap().len(), 2);

    assert_eq!(act(candidate, "unmatch").await.0, StatusCode::NO_CONTENT);
    let (status, body) = act(candidate, "unmatch").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "not_found");
    let now = read(&app, "/api/v1/review/count").await["count"]
        .as_i64()
        .unwrap();
    assert!(now > waiting, "{now} waiting, {waiting} before");
}

#[tokio::test]
async fn a_lone_leg_is_listed_and_becomes_a_transfer_that_undo_takes_back() {
    let (server, app) = claimed_app(Scenario::Steady).await;
    track(&app, "ACT-demo-checking", false).await;
    let card = track(&app, "ACT-demo-card", false).await;
    server.set_scenario(Scenario::CardPayment);
    sync_now(&app).await;
    let before = read(&app, "/api/v1/transfers").await;
    let lone = &before["lone"][0];
    let reason = lone["reason"].as_str().unwrap();
    assert!(reason.starts_with("looks like a transfer"), "{reason}");
    let id = lone["transaction"]["transaction_id"].as_i64().unwrap();
    let own = read(&app, &format!("/api/v1/transactions/{id}")).await["account_id"].clone();
    assert_ne!(own, card);

    let make = |id: i64, account: Value| {
        let request = Request::put(format!("/api/v1/transactions/{id}/transfer"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "account_id": account }).to_string()))
            .unwrap();
        send(app.router.clone(), with(&app.cookie, request))
    };
    let (status, body) = make(id, own).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["error"]["fields"]["account_id"],
        "Choose another account."
    );
    assert_eq!(make(9999, json!(card)).await.0, StatusCode::NOT_FOUND);
    let (status, body) = make(id, json!(card)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["transfer_account_id"], json!(card));
    let (status, body) = make(id, json!(card)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "already_decided");
    assert_ne!(read(&app, "/api/v1/transfers").await, before);

    let undo = post(&format!("/api/v1/review/{id}/undo"), &json!({}));
    let (status, _) = send(app.router.clone(), with(&app.cookie, undo)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(read(&app, "/api/v1/transfers").await, before);
}
