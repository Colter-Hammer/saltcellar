//! The classifier's retrain on a fake clock. The household is in Europe/Berlin, UTC+1 from late
//! October, so the nightly time is 02:30 UTC; the clock starts at 09:00 UTC.

use axum::http::{Request, StatusCode, header};
use domain::Money;
use domain::classifier::{Model, Row};
use domain::retrain_schedule::Trigger;
use jiff::SignedDuration;
use serde_json::json;

use super::{App, send, set_up, with};
use crate::retrain;

fn mins(n: i64) -> SignedDuration {
    SignedDuration::from_mins(n)
}

/// An install with six coffees and six fuel stops to learn from, and transaction 100 in Review.
/// The app has just started.
async fn started() -> App {
    let app = set_up().await;
    sqlx::raw_sql(
        r"INSERT INTO accounts (id, name, type, role) VALUES (1, 'Checking', 'checking', 'budgeted');
          INSERT INTO category_groups (id, name) VALUES (1, 'Out');
          INSERT INTO categories (id, group_id, name) VALUES (1, 1, 'Coffee'), (2, 1, 'Fuel');
          WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 6)
          INSERT INTO transactions (account_id, date, amount_minor, raw_description, category_id, source, dedupe_key)
            SELECT 1, '2026-10-01', -450, 'DEMO COFFEE', 1, 'import', 'c' || i FROM n
            UNION ALL SELECT 1, '2026-10-01', -4500, 'DEMO FUEL', 2, 'import', 'f' || i FROM n;
          INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, source, dedupe_key)
            VALUES (100, 1, '2026-10-02', -450, 'OTHER COFFEE', 'import', 'w');",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    retrain::app_started(&app.state).await.unwrap();
    app
}

async fn tick(app: &App) {
    retrain::tick(&app.state).await.unwrap();
}

/// `(trigger, examples, error_code)` of every run, oldest first; all must have finished.
async fn runs(app: &App) -> Vec<(String, Option<i64>, Option<String>)> {
    let open: i64 =
        sqlx::query_scalar("SELECT count(*) FROM classifier_runs WHERE finished_at IS NULL")
            .fetch_one(&app.pool)
            .await
            .unwrap();
    assert_eq!(open, 0);
    sqlx::query_as("SELECT trigger, examples, error_code FROM classifier_runs ORDER BY id")
        .fetch_all(&app.pool)
        .await
        .unwrap()
}

fn worked(trigger: &str, examples: i64) -> (String, Option<i64>, Option<String>) {
    (trigger.to_owned(), Some(examples), None)
}

#[tokio::test]
async fn a_missed_night_runs_shortly_after_the_start_and_stores_a_model() {
    let app = started().await;
    app.wait(mins(2));
    tick(&app).await;
    assert_eq!(runs(&app).await, []);
    app.wait(mins(1));
    tick(&app).await;
    tick(&app).await;
    assert_eq!(runs(&app).await, [worked("nightly", 12)]);

    let stored = db::classifier_model(&app.pool).await.unwrap().unwrap();
    let suggested = Model::from_bytes(&stored).unwrap().predict(Row {
        payee: "",
        description: "OTHER COFFEE",
        amount: Money::from_minor(-450),
    });
    assert_eq!(suggested[0].category, 1);

    // 02:29 UTC, then 02:30.
    app.wait(mins(17 * 60 + 26));
    tick(&app).await;
    assert_eq!(runs(&app).await.len(), 1);
    app.wait(mins(1));
    tick(&app).await;
    assert_eq!(runs(&app).await.len(), 2);
}

#[tokio::test]
async fn it_retrains_once_a_review_session_is_over() {
    let app = started().await;
    app.wait(mins(3));
    tick(&app).await;

    app.wait(mins(60));
    let pick = Request::put("/api/v1/transactions/100/category")
        .header(header::CONTENT_TYPE, "application/json")
        .body(json!({ "category_id": 1 }).to_string().into())
        .unwrap();
    let (status, body) = send(app.router.clone(), with(&app.cookie, pick)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    app.wait(mins(14));
    tick(&app).await;
    assert_eq!(runs(&app).await, [worked("nightly", 12)]);
    app.wait(mins(1));
    tick(&app).await;
    tick(&app).await;
    assert_eq!(
        runs(&app).await,
        [worked("nightly", 12), worked("review", 13)]
    );
}

#[tokio::test]
async fn a_failure_is_recorded_and_leaves_the_old_model() {
    let app = started().await;
    app.wait(mins(3));
    tick(&app).await;
    let old = db::classifier_model(&app.pool).await.unwrap();
    assert!(old.is_some());

    sqlx::raw_sql(
        "UPDATE transactions SET category_id = 2 WHERE raw_description = 'DEMO COFFEE' AND id < 4;
         CREATE TRIGGER full BEFORE UPDATE ON classifier_model
           BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    app.wait(SignedDuration::from_hours(24));
    tick(&app).await;
    tick(&app).await;
    let failed = ("nightly".to_owned(), None, Some("database".to_owned()));
    assert_eq!(runs(&app).await, [worked("nightly", 12), failed]);
    assert_eq!(db::classifier_model(&app.pool).await.unwrap(), old);

    // The next night works again.
    sqlx::raw_sql("DROP TRIGGER full")
        .execute(&app.pool)
        .await
        .unwrap();
    app.wait(SignedDuration::from_hours(24));
    tick(&app).await;
    assert_eq!(runs(&app).await[2], worked("nightly", 12));
    assert_ne!(db::classifier_model(&app.pool).await.unwrap(), old);
}

#[tokio::test]
async fn a_night_cut_short_by_a_restart_runs_after_it_but_only_once_more() {
    async fn cut_short(app: &App) {
        db::start_classifier_run(&app.pool, Trigger::Nightly, app.state.now())
            .await
            .unwrap();
        retrain::app_started(&app.state).await.unwrap();
    }
    let app = started().await;
    app.wait(mins(3));
    cut_short(&app).await;
    app.wait(mins(2));
    tick(&app).await;
    assert_eq!(runs(&app).await.len(), 1);
    app.wait(mins(1));
    tick(&app).await;
    let interrupted = ("nightly".to_owned(), None, Some("interrupted".to_owned()));
    assert_eq!(
        runs(&app).await,
        [interrupted.clone(), worked("nightly", 12)]
    );

    // The next night is cut short twice: it waits for the night after.
    app.wait(SignedDuration::from_hours(24));
    cut_short(&app).await;
    cut_short(&app).await;
    app.wait(mins(3));
    tick(&app).await;
    assert_eq!(runs(&app).await[2..], [interrupted.clone(), interrupted]);
    app.wait(SignedDuration::from_hours(24));
    tick(&app).await;
    assert_eq!(runs(&app).await[4..], [worked("nightly", 12)]);
}

#[tokio::test]
async fn two_ticks_at_once_retrain_once() {
    let app = started().await;
    app.wait(mins(3));
    tokio::join!(tick(&app), tick(&app));
    assert_eq!(runs(&app).await.len(), 1);
}

#[tokio::test]
async fn nothing_to_learn_from_leaves_no_model_and_is_no_failure() {
    let app = started().await;
    app.wait(mins(3));
    tick(&app).await;
    sqlx::query("DELETE FROM transactions")
        .execute(&app.pool)
        .await
        .unwrap();
    app.wait(SignedDuration::from_hours(24));
    tick(&app).await;
    assert_eq!(
        runs(&app).await,
        [worked("nightly", 12), worked("nightly", 0)]
    );
    assert_eq!(db::classifier_model(&app.pool).await.unwrap(), None);
}
