use std::collections::BTreeSet;

use domain::csv_import::FileRow;
use domain::feed::SyncedRow;
use domain::manual::{Entry, Lands};
use jiff::Timestamp;

use super::*;
use crate::tests::migrated;
use crate::{
    Author, CsvCommit, Resolution, SqlitePool, SyncTrigger, add_manual_transaction,
    apply_synced_rows, apply_synced_rows_in_run, categorize_leftovers, commit_csv_import,
    delete_bank_row, delete_manual_transaction, dropped_rows, pipeline_due, reject_transfer,
    resolve_sync_flag, restore_dropped, review_count, run_pipeline, set_category, start_sync_run,
    undo_import, update_manual_transaction,
};
use crate::{
    Decision, MakeTransferError, TransferError, confirm_transfer, make_transfer, undo_review,
    unmatch_transfer,
};

const CHECKING: i64 = 1;
const CARD: i64 = 2;
const SAVINGS: i64 = 3;

fn date(text: &str) -> Date {
    let d: jiff::civil::Date = text.parse().unwrap();
    Date::from_ymd(d.year(), d.month(), d.day()).unwrap()
}

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn now() -> Timestamp {
    at("2026-10-21T09:00:00Z")
}

async fn exec(pool: &SqlitePool, sql: &'static str) {
    sqlx::raw_sql(sql).execute(pool).await.unwrap();
}

/// Three budgeted accounts, a login, two categories and Demo Shop, whose history is Groceries.
async fn ledger() -> (tempfile::TempDir, SqlitePool) {
    let (dir, pool) = migrated().await;
    exec(
        &pool,
        "INSERT INTO users (id, username, display_name, password_hash)
           VALUES (1, 'alex', 'Alex', 'x');
         INSERT INTO accounts (id, name, type, role) VALUES
           (1, 'Checking 0011', 'checking', 'budgeted'), (2, 'Card 0022', 'credit_card', 'budgeted'),
           (3, 'Savings 0033', 'savings', 'budgeted');
         INSERT INTO category_groups (id, name) VALUES (1, 'Food');
         INSERT INTO categories (id, group_id, name) VALUES (1, 1, 'Groceries'), (2, 1, 'Other');
         INSERT INTO payees (id, name) VALUES (1, 'Demo Shop');
         INSERT INTO transactions (account_id, date, amount_minor, payee_id, raw_description,
             category_id, categorized_by, source, dedupe_key)
           VALUES (1, '2026-01-01', -1, 1, 'DEMO SHOP', 1, 'user', 'import', 'past');",
    )
    .await;
    (dir, pool)
}

fn row(id: &str, day: &str, amount: i64, text: &str) -> SyncedRow {
    SyncedRow {
        external_id: id.to_owned(),
        date: date(day),
        amount: Money::from_minor(amount),
        pending: false,
        raw_description: text.to_uppercase(),
        payee_text: text.to_owned(),
    }
}

fn pending(row: SyncedRow) -> SyncedRow {
    SyncedRow {
        pending: true,
        ..row
    }
}

/// A sync of one account.
async fn sync(pool: &SqlitePool, account: i64, rows: &[SyncedRow]) {
    apply_synced_rows(pool, account, rows, date("2026-09-20"), now())
        .await
        .unwrap();
}

/// One run over several accounts.
async fn sync_all(pool: &SqlitePool, accounts: &[(i64, Vec<SyncedRow>)]) {
    exec(
        pool,
        "INSERT OR IGNORE INTO connections (id, provider, label, secret_encrypted)
         VALUES (1, 'simplefin', 'Demo', x'00')",
    )
    .await;
    let run = start_sync_run(pool, 1, SyncTrigger::Manual, now())
        .await
        .unwrap();
    for (account, rows) in accounts {
        apply_synced_rows_in_run(pool, run, *account, rows, date("2026-09-20"), now())
            .await
            .unwrap();
    }
    run_pipeline(pool, now()).await.unwrap();
}

/// `(from, to, state, mismatch)` of every transfer, its legs by bank id.
async fn transfers(pool: &SqlitePool) -> Vec<(Option<String>, Option<String>, String, bool)> {
    sqlx::query_as(
        "SELECT f.external_id, t.external_id, tr.state, tr.mismatch_flag
         FROM transfers tr LEFT JOIN transactions f ON f.id = tr.from_txn_id
           LEFT JOIN transactions t ON t.id = tr.to_txn_id ORDER BY tr.id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

fn pair(from: &str, to: &str, state: &str) -> (Option<String>, Option<String>, String, bool) {
    (
        Some(from.to_owned()),
        Some(to.to_owned()),
        state.to_owned(),
        false,
    )
}

/// `(category, categorized_by, awaiting_transfer_until)` of the row with bank id `id`.
async fn filed(pool: &SqlitePool, id: &str) -> (Option<i64>, Option<String>, Option<String>) {
    sqlx::query_as(
        "SELECT category_id, categorized_by, awaiting_transfer_until
         FROM transactions WHERE external_id = ?",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn id_of(pool: &SqlitePool, id: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM transactions WHERE external_id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// What counts as spending or income, besides the one past row.
async fn counted(pool: &SqlitePool) -> Vec<(Option<i64>, i64)> {
    sqlx::query_as(
        "SELECT category_id, amount_minor FROM v_category_lines
         WHERE date > '2026-01-01' ORDER BY amount_minor",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

fn leg() -> (Option<i64>, Option<String>, Option<String>) {
    (None, Some("transfer".to_owned()), None)
}

const NONE: (Option<i64>, Option<String>, Option<String>) = (None, None, None);

fn payment() -> [(i64, Vec<SyncedRow>); 2] {
    [
        (
            CHECKING,
            vec![row("out", "2026-10-20", -900, "Demo Crcardpmt")],
        ),
        (
            CARD,
            vec![row("in", "2026-10-19", 900, "Payment Thank You")],
        ),
    ]
}

#[tokio::test]
async fn a_strong_pair_is_confirmed_and_stays_out_of_review_and_spending() {
    let (_dir, pool) = ledger().await;
    sync_all(&pool, &payment()).await;
    assert_eq!(transfers(&pool).await, [pair("out", "in", "confirmed")]);
    let by: (String, i64, i64) =
        sqlx::query_as("SELECT matched_by, from_account_id, to_account_id FROM transfers")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(by, ("auto".to_owned(), CHECKING, CARD));
    assert_eq!(filed(&pool, "out").await, leg());
    assert_eq!(filed(&pool, "in").await, leg());
    assert_eq!(review_count(&pool).await.unwrap(), 0);
    assert_eq!(counted(&pool).await, []);
}

#[tokio::test]
async fn a_leg_that_waited_or_was_auto_categorized_pairs_when_its_partner_comes() {
    let (_dir, pool) = ledger().await;
    let [(_, mut out), (_, into)] = payment();
    out.push(row("shop", "2026-10-20", -500, "Demo Shop"));
    sync(&pool, CHECKING, &out).await;
    // Alone, the payment waits; the shop is categorized from its payee's history.
    assert_eq!(
        filed(&pool, "out").await,
        (None, None, Some("2026-10-25".to_owned()))
    );
    assert_eq!(
        filed(&pool, "shop").await,
        (Some(1), Some("history".to_owned()), None)
    );
    assert_eq!(review_count(&pool).await.unwrap(), 0);
    assert_eq!(counted(&pool).await, [(None, -900), (Some(1), -500)]);

    sync(&pool, CARD, &into).await;
    sync(
        &pool,
        SAVINGS,
        &[row("save", "2026-10-20", 500, "Transfer")],
    )
    .await;
    assert_eq!(
        transfers(&pool).await,
        [
            pair("out", "in", "confirmed"),
            pair("shop", "save", "confirmed")
        ]
    );
    for id in ["out", "in", "shop", "save"] {
        assert_eq!(filed(&pool, id).await, leg(), "{id}");
    }
}

#[tokio::test]
async fn rivals_in_one_run_make_a_pair_weak_whichever_account_comes_first() {
    for savings_first in [false, true] {
        let (_dir, pool) = ledger().await;
        let mut accounts = payment().to_vec();
        let rival = (SAVINGS, vec![row("rival", "2026-10-20", 900, "Deposit")]);
        accounts.insert(if savings_first { 0 } else { 2 }, rival);
        sync_all(&pool, &accounts).await;
        let found = transfers(&pool).await;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].2, "suggested", "{savings_first}");
    }
}

#[tokio::test]
async fn a_weak_pair_stays_out_of_review_and_uncategorized() {
    let (_dir, pool) = ledger().await;
    sync_all(
        &pool,
        &[
            (CHECKING, vec![row("out", "2026-10-20", -500, "Demo Shop")]),
            (SAVINGS, vec![row("in", "2026-10-20", 500, "Deposit")]),
        ],
    )
    .await;
    assert_eq!(transfers(&pool).await, [pair("out", "in", "suggested")]);
    assert_eq!(filed(&pool, "out").await, NONE);
    assert_eq!(filed(&pool, "in").await, NONE);
    assert_eq!(review_count(&pool).await.unwrap(), 0);
    assert_eq!(counted(&pool).await, []);
}

#[tokio::test]
async fn a_pending_leg_keeps_its_pair_when_it_posts() {
    let (_dir, pool) = ledger().await;
    let [(_, out), into] = payment();
    let out = out[0].clone();
    sync_all(&pool, &[(CHECKING, vec![pending(out.clone())]), into]).await;
    assert_eq!(transfers(&pool).await, [pair("out", "in", "confirmed")]);
    let id = id_of(&pool, "out").await;

    let posted = SyncedRow {
        external_id: "posted".to_owned(),
        ..out
    };
    sync(&pool, CHECKING, &[posted]).await;
    assert_eq!(id_of(&pool, "posted").await, id);
    assert_eq!(transfers(&pool).await, [pair("posted", "in", "confirmed")]);
    assert_eq!(filed(&pool, "posted").await, leg());
}

#[tokio::test]
async fn a_vanished_pending_leg_takes_the_pair_with_it_and_the_other_leg_waits_again() {
    let (_dir, pool) = ledger().await;
    let [(_, out), into] = payment();
    sync_all(&pool, &[(CHECKING, vec![pending(out[0].clone())]), into]).await;
    sync(&pool, CHECKING, &[]).await;
    assert_eq!(transfers(&pool).await.len(), 1);
    sync(&pool, CHECKING, &[]).await;
    assert_eq!(transfers(&pool).await, []);
    assert_eq!(
        filed(&pool, "in").await,
        (None, None, Some("2026-10-24".to_owned()))
    );
}

#[tokio::test]
async fn a_changed_amount_unpairs_an_automatic_pair_and_flags_a_confirmed_one() {
    for confirmed in [false, true] {
        let (_dir, pool) = ledger().await;
        sync_all(&pool, &payment()).await;
        if confirmed {
            exec(&pool, "UPDATE transfers SET confirmed_by = 1").await;
        }
        sync(
            &pool,
            CHECKING,
            &[row("out", "2026-10-20", -950, "Transfer")],
        )
        .await;
        if confirmed {
            let mut flagged = pair("out", "in", "confirmed");
            flagged.3 = true;
            assert_eq!(transfers(&pool).await, [flagged]);
        } else {
            assert_eq!(transfers(&pool).await, []);
            assert_eq!(
                filed(&pool, "out").await,
                (None, None, Some("2026-10-25".to_owned()))
            );
            assert_eq!(
                filed(&pool, "in").await,
                (None, None, Some("2026-10-24".to_owned()))
            );
        }
        // The amount goes back: they pair again, and the flag goes.
        sync(
            &pool,
            CHECKING,
            &[row("out", "2026-10-20", -900, "Transfer")],
        )
        .await;
        assert_eq!(transfers(&pool).await, [pair("out", "in", "confirmed")]);
    }
}

#[tokio::test]
async fn a_confirmed_pair_whose_leg_is_deleted_is_kept_and_flagged() {
    let (_dir, pool) = ledger().await;
    sync_all(&pool, &payment()).await;
    exec(&pool, "UPDATE transfers SET confirmed_by = 1").await;
    let out = id_of(&pool, "out").await;
    delete_bank_row(&pool, out, 1, now()).await.unwrap();
    assert_eq!(
        transfers(&pool).await,
        [(None, Some("in".to_owned()), "confirmed".to_owned(), true)]
    );
    assert_eq!(filed(&pool, "in").await, leg());
    // Only a transfer a person typed in takes another row that fits.
    let shop = row("shop", "2026-10-20", -900, "Demo Shop");
    sync(&pool, CHECKING, &[shop]).await;
    assert_eq!(
        filed(&pool, "shop").await,
        (Some(1), Some("history".to_owned()), None)
    );
}

#[tokio::test]
async fn deleting_a_leg_of_an_automatic_pair_sends_the_other_through_the_pipeline() {
    let (_dir, pool) = ledger().await;
    sync(
        &pool,
        CHECKING,
        &[row("out", "2026-10-20", -500, "Demo Shop")],
    )
    .await;
    sync(&pool, SAVINGS, &[row("in", "2026-10-20", 500, "Transfer")]).await;
    let gone = id_of(&pool, "in").await;
    delete_bank_row(&pool, gone, 1, now()).await.unwrap();
    assert_eq!(transfers(&pool).await, []);
    assert_eq!(
        filed(&pool, "out").await,
        (Some(1), Some("history".to_owned()), None)
    );
}

#[tokio::test]
async fn a_lone_legs_wait_ends_with_its_last_day_and_the_pipeline_takes_it() {
    let (_dir, pool) = ledger().await;
    sync(
        &pool,
        CHECKING,
        &[row("out", "2026-10-20", -500, "Transfer")],
    )
    .await;
    let last_day = at("2026-10-25T23:00:00Z");
    assert!(!pipeline_due(&pool, last_day).await.unwrap());
    run_pipeline(&pool, last_day).await.unwrap();
    assert_eq!(review_count(&pool).await.unwrap(), 0);

    let after = at("2026-10-26T01:00:00Z");
    assert!(pipeline_due(&pool, after).await.unwrap());
    run_pipeline(&pool, after).await.unwrap();
    assert_eq!(filed(&pool, "out").await, NONE);
    assert_eq!(review_count(&pool).await.unwrap(), 1);
    assert!(!pipeline_due(&pool, after).await.unwrap());
}

#[tokio::test]
async fn a_row_a_person_categorized_is_never_a_leg() {
    let (_dir, pool) = ledger().await;
    let [out, into] = payment();
    sync_all(&pool, &[out]).await;
    let decision = crate::Decision {
        category_id: 2,
        user_id: 1,
        display_name: "Alex",
        at: now(),
    };
    set_category(&pool, id_of(&pool, "out").await, &decision)
        .await
        .unwrap();
    sync_all(&pool, &[into]).await;
    assert_eq!(transfers(&pool).await, []);
    let (category, by, _) = filed(&pool, "out").await;
    assert_eq!((category, by.as_deref()), (Some(2), Some("user")));
}

fn entry(lands: Lands) -> Entry {
    Entry {
        account_id: CHECKING,
        date: date("2026-10-20"),
        amount: Money::from_minor(-900),
        payee: Some("Demo Transfer".to_owned()),
        memo: None,
        tags: Vec::new(),
        lands,
    }
}

fn author() -> Author<'static> {
    Author {
        user_id: 1,
        display_name: "Alex",
        at: now(),
    }
}

#[tokio::test]
async fn a_manual_row_is_only_a_candidate_and_keeps_its_category() {
    let (_dir, pool) = ledger().await;
    let id = add_manual_transaction(&pool, &entry(Lands::Category(2)), &author())
        .await
        .unwrap();
    sync(&pool, CARD, &payment()[1].1).await;
    let found: Vec<(i64, String)> = sqlx::query_as("SELECT from_txn_id, state FROM transfers")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(found, [(id, "suggested".to_owned())]);
    let kept: (Option<i64>, String) =
        sqlx::query_as("SELECT category_id, categorized_by FROM transactions WHERE id = ?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(kept, (Some(2), "user".to_owned()));
    assert_eq!(counted(&pool).await, []);
}

#[tokio::test]
async fn a_manual_transfers_other_leg_fills_in_whichever_comes_first() {
    for synced_first in [false, true] {
        let (_dir, pool) = ledger().await;
        let into = payment()[1].1.clone();
        if synced_first {
            sync(&pool, CARD, &into).await;
        }
        let id = add_manual_transaction(&pool, &entry(Lands::TransferWith(CARD)), &author())
            .await
            .unwrap();
        if !synced_first {
            sync(&pool, CARD, &into).await;
        }
        let into = id_of(&pool, "in").await;
        let legs = || async {
            sqlx::query_as::<_, (i64, Option<i64>, String)>(
                "SELECT from_txn_id, to_txn_id, matched_by FROM transfers",
            )
            .fetch_all(&pool)
            .await
            .unwrap()
        };
        let filled = [(id, Some(into), "manual".to_owned())];
        assert_eq!(legs().await, filled, "{synced_first}");
        assert_eq!(filed(&pool, "in").await, leg());

        // An edit that still matches keeps the other leg; another account lets it go.
        let memo = Entry {
            memo: Some("Card".to_owned()),
            ..entry(Lands::TransferWith(CARD))
        };
        update_manual_transaction(&pool, id, &memo, &author())
            .await
            .unwrap();
        assert_eq!(legs().await, filled, "{synced_first}");
        update_manual_transaction(&pool, id, &entry(Lands::TransferWith(SAVINGS)), &author())
            .await
            .unwrap();
        assert_eq!(legs().await, [(id, None, "manual".to_owned())]);
        assert_eq!(filed(&pool, "in").await.1, None);
    }
}

/// Checking's `out` and `dup`, the same payment sent twice, `dup` flagged a possible duplicate, and
/// the card's `in`. `leg` is the one of the two paired with `in`.
async fn duplicated(leg: &str) -> (tempfile::TempDir, SqlitePool) {
    let (dir, pool) = ledger().await;
    exec(
        &pool,
        "INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, source,
             external_id, dedupe_key, sync_flag, possible_duplicate_of)
           VALUES (11, 1, '2026-10-20', -900, 'PMT', 'provider', 'out', 'a', NULL, NULL),
                  (12, 1, '2026-10-20', -900, 'PMT', 'provider', 'dup', 'b', 'possible_duplicate', 11),
                  (13, 2, '2026-10-20', 900, 'PMT', 'provider', 'in', 'c', NULL, NULL);",
    )
    .await;
    let mut conn = pool.acquire().await.unwrap();
    let from = if leg == "out" { 11 } else { 12 };
    write_pair(&mut conn, Pair { from, to: 13 }, true)
        .await
        .unwrap();
    drop(conn);
    (dir, pool)
}

async fn merge(pool: &SqlitePool) {
    resolve_sync_flag(pool, 12, Resolution::Merge, 1, now())
        .await
        .unwrap();
}

/// A person's category on the row with id `id`.
async fn categorized(pool: &SqlitePool, id: i64, by: &str) {
    sqlx::query("UPDATE transactions SET category_id = 2, categorized_by = ? WHERE id = ?")
        .bind(by)
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_merge_never_leaves_a_transfer_leg_with_a_category() {
    // The app's pair gives way to what a person decided on the older row; its partner waits again.
    let (_dir, pool) = duplicated("dup").await;
    categorized(&pool, 11, "user").await;
    merge(&pool).await;
    assert_eq!(transfers(&pool).await, []);
    assert_eq!(
        filed(&pool, "dup").await,
        (Some(2), Some("user".to_owned()), None)
    );
    assert_eq!(
        filed(&pool, "in").await,
        (None, None, Some("2026-10-25".to_owned()))
    );

    // An Actual category doesn't undo it, nor does a person's undo a pair a person confirmed.
    for (by, confirmed) in [("import", false), ("user", true)] {
        let (_dir, pool) = duplicated("dup").await;
        categorized(&pool, 11, by).await;
        if confirmed {
            exec(&pool, "UPDATE transfers SET confirmed_by = 1").await;
        }
        merge(&pool).await;
        assert_eq!(
            transfers(&pool).await,
            [pair("dup", "in", "confirmed")],
            "{by}"
        );
        assert_eq!(filed(&pool, "dup").await, leg(), "{by}");
    }

    // The older row's pair moves, but not onto a row with a person's category.
    let (_dir, pool) = duplicated("out").await;
    merge(&pool).await;
    assert_eq!(transfers(&pool).await, [pair("dup", "in", "confirmed")]);
    assert_eq!(filed(&pool, "dup").await, leg());
    let (_dir, pool) = duplicated("out").await;
    categorized(&pool, 12, "user").await;
    merge(&pool).await;
    assert_eq!(transfers(&pool).await, []);
    assert_eq!(
        filed(&pool, "dup").await,
        (Some(2), Some("user".to_owned()), None)
    );
}

fn file(rows: &[(&str, i64, &str)]) -> Vec<FileRow> {
    rows.iter()
        .enumerate()
        .map(|(n, (day, amount, text))| FileRow {
            row: n + 2,
            date: date(day),
            post_date: None,
            amount: Money::from_minor(*amount),
            description: (*text).to_owned(),
            category: None,
            memo: None,
            import_ref: format!("ref-{n}"),
        })
        .collect()
}

#[tokio::test]
async fn a_file_row_pairs_with_a_synced_one_and_undoing_the_file_lets_it_go() {
    let (_dir, pool) = ledger().await;
    sync(
        &pool,
        CHECKING,
        &[row("out", "2026-10-20", -500, "Demo Shop")],
    )
    .await;
    let batch = commit_csv_import(
        &pool,
        CsvCommit {
            account_id: CARD,
            file_name: "demo.csv",
            header_signature: "sig",
            config: "{}",
            rows: file(&[("2026-10-20", 500, "PAYMENT THANK YOU")]),
            keep: &BTreeSet::new(),
            unreadable: 0,
            imported_by: 1,
            today: date("2026-10-21"),
        },
    )
    .await
    .unwrap()
    .batch_id;
    assert_eq!(transfers(&pool).await.len(), 1);
    assert_eq!(filed(&pool, "out").await, leg());

    undo_import(&pool, batch, false, now()).await.unwrap();
    assert_eq!(transfers(&pool).await, []);
    assert_eq!(
        filed(&pool, "out").await,
        (Some(1), Some("history".to_owned()), None)
    );
}

#[tokio::test]
async fn a_row_actual_marked_transfer_pairs_on_its_mark_and_alone_is_a_lone_leg() {
    let (_dir, pool) = ledger().await;
    exec(
        &pool,
        "INSERT INTO import_batches (id, format, file_name, added, matched, skipped, imported_at)
           VALUES (1, 'actual', 'fake.zip', 3, 0, 0, '2026-10-21T09:00:00.000Z');
         INSERT INTO transactions (id, account_id, date, amount_minor, payee_id, raw_description,
             source, external_id, dedupe_key)
           VALUES (21, 1, '2026-10-10', -700, 1, 'DEMO', 'import', 'marked', 'a'),
                  (22, 2, '2026-10-10', 700, 1, 'DEMO', 'import', 'other', 'b'),
                  (23, 1, '2026-10-10', -800, 1, 'DEMO SHOP', 'import', 'alone', 'c');
         INSERT INTO import_batch_rows
             (batch_id, transaction_id, outcome, import_ref, source_disposition)
           VALUES (1, 21, 'inserted', 'a', 'transfer'), (1, 22, 'inserted', 'b', 'uncategorized'),
                  (1, 23, 'inserted', 'c', 'transfer');",
    )
    .await;
    assert_eq!(categorize_leftovers(&pool, now()).await.unwrap(), 3);
    assert_eq!(
        transfers(&pool).await,
        [pair("marked", "other", "confirmed")]
    );
    // Its payee's history doesn't categorize it: the household marked it a transfer.
    assert_eq!(filed(&pool, "alone").await, NONE);
    assert_eq!(lone(&pool).await, ["alone"]);
    // Like any Transfer candidate, it neither waits in Review nor counts as spending.
    assert_eq!(review_count(&pool).await.unwrap(), 0);
    assert_eq!(counted(&pool).await, []);
    assert_eq!(categorize_leftovers(&pool, now()).await.unwrap(), 0);
}

#[tokio::test]
async fn a_dropped_leg_restored_is_detected_again() {
    let (_dir, pool) = ledger().await;
    let [(_, out), into] = payment();
    sync_all(&pool, &[(CHECKING, vec![pending(out[0].clone())]), into]).await;
    exec(
        &pool,
        "UPDATE transactions SET memo = 'mine' WHERE external_id = 'out'",
    )
    .await;
    sync(&pool, CHECKING, &[]).await;
    sync(&pool, CHECKING, &[]).await;
    assert_eq!(transfers(&pool).await, []);
    let dropped = dropped_rows(&pool, now()).await.unwrap()[0].id;
    restore_dropped(&pool, dropped, 1, now()).await.unwrap();
    assert_eq!(transfers(&pool).await, [pair("out", "in", "confirmed")]);
    assert_eq!(filed(&pool, "out").await, leg());
}

/// A manual row, `Transfer to` the card, filled by the card's `in`.
async fn typed_transfer(pool: &SqlitePool) -> i64 {
    let id = add_manual_transaction(pool, &entry(Lands::TransferWith(CARD)), &author())
        .await
        .unwrap();
    sync(pool, CARD, &payment()[1].1).await;
    assert_eq!(filed(pool, "in").await, leg());
    id
}

#[tokio::test]
async fn taking_back_a_typed_transfer_lets_its_other_leg_go() {
    for delete in [true, false] {
        let (_dir, pool) = ledger().await;
        let id = typed_transfer(&pool).await;
        if delete {
            delete_manual_transaction(&pool, id, now()).await.unwrap();
        } else {
            update_manual_transaction(&pool, id, &entry(Lands::Category(2)), &author())
                .await
                .unwrap();
        }
        // Edited into a category, it isn't offered as a candidate again, now or when the wait ends.
        assert_eq!(transfers(&pool).await, [], "{delete}");
        assert_eq!(
            filed(&pool, "in").await,
            (None, None, Some("2026-10-24".to_owned()))
        );
        run_pipeline(&pool, at("2026-10-25T09:00:00Z"))
            .await
            .unwrap();
        assert_eq!(transfers(&pool).await, [], "{delete}");
        assert_eq!(filed(&pool, "in").await, NONE);
        assert_eq!(review_count(&pool).await.unwrap(), 1);
    }
}

#[tokio::test]
async fn undoing_an_import_keeps_a_typed_transfer_and_an_account_it_names() {
    let (_dir, pool) = ledger().await;
    exec(
        &pool,
        "INSERT INTO import_batches (id, format, file_name, added, matched, skipped)
           VALUES (1, 'actual', 'fake.zip', 1, 0, 0);
         UPDATE accounts SET created_by_batch_id = 1 WHERE id = 2;
         INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, source,
             external_id, dedupe_key, created_at, updated_at)
           VALUES (31, 2, '2026-10-20', 900, 'PMT', 'import', 'in', 'a', 'x', 'x');
         INSERT INTO import_batch_rows (batch_id, transaction_id, outcome, import_ref)
           VALUES (1, 31, 'inserted', 'a');",
    )
    .await;
    let id = add_manual_transaction(&pool, &entry(Lands::TransferWith(CARD)), &author())
        .await
        .unwrap();
    assert_eq!(filed(&pool, "in").await, leg());
    undo_import(&pool, 1, false, now()).await.unwrap();
    let kept: Vec<(i64, Option<i64>, i64)> =
        sqlx::query_as("SELECT from_txn_id, to_txn_id, to_account_id FROM transfers")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(kept, [(id, None, CARD)]);
    assert_eq!(review_count(&pool).await.unwrap(), 0);
}

#[tokio::test]
async fn a_bank_row_that_takes_over_a_manual_candidate_takes_its_category_and_isnt_a_leg() {
    let taken = (Some(2), Some("user".to_owned()), None);
    let waits = (None, None, Some("2026-10-24".to_owned()));
    // Adopted by sync.
    let (_dir, pool) = ledger().await;
    add_manual_transaction(&pool, &entry(Lands::Category(2)), &author())
        .await
        .unwrap();
    sync(&pool, CARD, &payment()[1].1).await;
    assert_eq!(transfers(&pool).await.len(), 1);
    let bank = row("bank", "2026-10-20", -900, "Demo Transfer");
    sync(&pool, CHECKING, &[bank]).await;
    assert_eq!(transfers(&pool).await, []);
    assert_eq!(filed(&pool, "bank").await, taken);
    assert_eq!(filed(&pool, "in").await, waits);

    // Merged, also into a row a person categorized: the older one's category wins.
    for flagged in [None, Some(1)] {
        let (_dir, pool) = ledger().await;
        let id = add_manual_transaction(&pool, &entry(Lands::Category(2)), &author())
            .await
            .unwrap();
        sync(&pool, CARD, &payment()[1].1).await;
        sqlx::query(
            "INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, source,
                 external_id, dedupe_key, sync_flag, possible_duplicate_of, category_id,
                 categorized_by)
               VALUES (12, 1, '2026-10-20', -950, 'PMT', 'provider', 'bank', 'b',
                 'possible_manual_match', ?1, ?2, CASE WHEN ?2 IS NULL THEN NULL ELSE 'user' END)",
        )
        .bind(id)
        .bind(flagged)
        .execute(&pool)
        .await
        .unwrap();
        resolve_sync_flag(&pool, 12, Resolution::AcceptMatch, 1, now())
            .await
            .unwrap();
        assert_eq!(transfers(&pool).await, [], "{flagged:?}");
        assert_eq!(filed(&pool, "bank").await, taken, "{flagged:?}");
        assert_eq!(filed(&pool, "in").await, waits, "{flagged:?}");
    }
}

#[tokio::test]
async fn a_waiting_leg_whose_new_text_isnt_a_transfer_stops_waiting() {
    let (_dir, pool) = ledger().await;
    let held = pending(row("out", "2026-10-20", -500, "Transfer"));
    sync(&pool, CHECKING, &[held]).await;
    sync(
        &pool,
        CHECKING,
        &[row("out", "2026-10-20", -550, "Deposit")],
    )
    .await;
    assert_eq!(filed(&pool, "out").await, NONE);
    assert_eq!(review_count(&pool).await.unwrap(), 1);
}

/// The backfill of migration 0026, on rows as the version before it left them.
#[tokio::test]
async fn upgrading_marks_the_uncategorized_rows_there_already() {
    let (_dir, pool) = ledger().await;
    exec(
        &pool,
        "INSERT INTO import_batches (id, format, file_name, added, matched, skipped)
           VALUES (1, 'actual', 'fake.zip', 3, 0, 0);
         INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, source,
             categorization_reason, dedupe_key, category_id, categorized_by)
           VALUES (41, 1, '2026-10-01', -1, 'A', 'provider', 'new payee', 'a', NULL, NULL),
                  (42, 1, '2026-10-01', -2, 'B', 'provider', '1 of 1', 'b', 1, 'history'),
                  (43, 1, '2026-10-01', -3, 'C', 'import', 'new payee', 'c', NULL, NULL),
                  (44, 1, '2026-10-01', -4, 'D', 'import', NULL, 'd', NULL, NULL),
                  (45, 1, '2026-10-01', -5, 'E', 'import', NULL, 'e', NULL, NULL);
         INSERT INTO import_batch_rows
             (batch_id, transaction_id, outcome, import_ref, source_disposition)
           VALUES (1, 43, 'inserted', 'c', 'uncategorized'), (1, 44, 'inserted', 'd', 'transfer'),
                  (1, 45, 'inserted', 'e', 'undecided');",
    )
    .await;
    let migration = include_str!("../../../migrations/0026_transfer_detection.sql");
    let backfill = &migration[migration.rfind("UPDATE transactions").unwrap()..];
    sqlx::raw_sql(sqlx::AssertSqlSafe(backfill))
        .execute(&pool)
        .await
        .unwrap();
    let marked: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM transactions WHERE needs_pipeline = 1 ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(marked, [41, 43]);
}

#[tokio::test]
async fn editing_a_candidates_memo_keeps_it_a_candidate() {
    let (_dir, pool) = ledger().await;
    let id = add_manual_transaction(&pool, &entry(Lands::Category(2)), &author())
        .await
        .unwrap();
    sync(&pool, CARD, &payment()[1].1).await;
    let memo = Entry {
        memo: Some("Card".to_owned()),
        ..entry(Lands::Category(2))
    };
    update_manual_transaction(&pool, id, &memo, &author())
        .await
        .unwrap();
    let found = transfers(&pool).await;
    assert_eq!(
        found,
        [(None, Some("in".to_owned()), "suggested".to_owned(), false)]
    );
    assert_eq!(counted(&pool).await, []);
}

#[tokio::test]
async fn a_wait_that_ends_as_a_partner_comes_isnt_categorized_too() {
    let (_dir, pool) = ledger().await;
    exec(
        &pool,
        "INSERT INTO transactions (id, account_id, date, amount_minor, payee_id, raw_description,
             source, external_id, dedupe_key, awaiting_transfer_until, needs_pipeline)
           VALUES (51, 1, '2026-10-20', -900, 1, 'PMT', 'provider', 'out', 'a', '2026-10-25', 0),
                  (52, 2, '2026-10-21', 900, NULL, 'X', 'provider', 'in1', 'b', NULL, 1),
                  (53, 2, '2026-10-22', 900, NULL, 'Y', 'provider', 'in2', 'c', NULL, 1);",
    )
    .await;
    run_pipeline(&pool, at("2026-10-27T09:00:00Z"))
        .await
        .unwrap();
    assert_eq!(transfers(&pool).await, [pair("out", "in1", "suggested")]);
    assert_eq!(filed(&pool, "out").await, NONE);
}

#[tokio::test]
async fn a_wait_that_ends_under_decide_later_leaves_the_row_to_the_household() {
    let (_dir, pool) = ledger().await;
    exec(
        &pool,
        "INSERT INTO import_batches (id, format, file_name, added, matched, skipped)
           VALUES (1, 'actual', 'fake.zip', 0, 1, 0);
         INSERT INTO transactions (id, account_id, date, amount_minor, payee_id, raw_description,
             source, external_id, dedupe_key, awaiting_transfer_until)
           VALUES (51, 1, '2026-10-20', -900, 1, 'PMT', 'provider', 'out', 'a', '2026-10-25');
         INSERT INTO import_batch_rows
             (batch_id, transaction_id, outcome, import_ref, source_disposition)
           VALUES (1, 51, 'matched', 'a', 'undecided');",
    )
    .await;
    run_pipeline(&pool, at("2026-10-27T09:00:00Z"))
        .await
        .unwrap();
    assert_eq!(filed(&pool, "out").await, NONE);
}

/// A pair neither side of which says transfer: Demo Shop out of checking, and into savings.
async fn candidate(pool: &SqlitePool) -> i64 {
    let rows = [
        (CHECKING, vec![row("out", "2026-10-20", -500, "Demo Shop")]),
        (SAVINGS, vec![row("in", "2026-10-20", 500, "Demo Deposit")]),
    ];
    sync_all(pool, &rows).await;
    assert_eq!(transfers(pool).await, [pair("out", "in", "suggested")]);
    only_transfer(pool).await
}

async fn only_transfer(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT id FROM transfers")
        .fetch_one(pool)
        .await
        .unwrap()
}

/// `(candidates, matched)` on the Transfers screen.
async fn on_screen(pool: &SqlitePool) -> (usize, usize) {
    let found = crate::transfers(pool).await.unwrap();
    (found.candidates.len(), found.matched.len())
}

#[tokio::test]
async fn confirming_a_candidate_makes_it_a_persons_transfer() {
    let (_dir, pool) = ledger().await;
    let id = candidate(&pool).await;
    assert_eq!(on_screen(&pool).await, (1, 0));
    let shown = crate::transfers(&pool).await.unwrap().candidates.remove(0);
    assert_eq!(
        (shown.from_account.as_str(), shown.to_account.as_str()),
        ("Checking 0011", "Savings 0033")
    );
    let from = shown.from.unwrap();
    assert_eq!(from.payee.as_deref(), Some("Demo Shop"));
    assert_eq!(
        (from.date.as_str(), from.amount_minor),
        ("2026-10-20", -500)
    );

    let early = unmatch_transfer(&pool, id, now()).await;
    assert!(matches!(early, Err(TransferError::Changed)), "{early:?}");
    confirm_transfer(&pool, id, 1).await.unwrap();
    assert_eq!(transfers(&pool).await, [pair("out", "in", "confirmed")]);
    assert_eq!(on_screen(&pool).await, (0, 1));
    assert_eq!(filed(&pool, "out").await, leg());
    assert_eq!(filed(&pool, "in").await, leg());
    assert_eq!(counted(&pool).await, []);
    let by: Option<i64> = sqlx::query_scalar("SELECT confirmed_by FROM transfers")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(by, Some(1));

    for again in [
        confirm_transfer(&pool, id, 1).await,
        reject_transfer(&pool, id, now()).await,
    ] {
        assert!(matches!(again, Err(TransferError::Changed)), "{again:?}");
    }
    let gone = confirm_transfer(&pool, 99, 1).await;
    assert!(matches!(gone, Err(TransferError::NotFound)), "{gone:?}");
}

#[tokio::test]
async fn a_rejected_candidates_legs_go_through_the_pipeline_and_never_pair_again() {
    let (_dir, pool) = ledger().await;
    let id = candidate(&pool).await;
    reject_transfer(&pool, id, now()).await.unwrap();
    assert_eq!(on_screen(&pool).await, (0, 0));
    // One side is filed from its payee's history; the other waits in Review.
    assert_eq!(
        filed(&pool, "out").await,
        (Some(1), Some("history".to_owned()), None)
    );
    assert_eq!(filed(&pool, "in").await, NONE);
    assert_eq!(review_count(&pool).await.unwrap(), 1);
    assert_eq!(counted(&pool).await, [(Some(1), -500), (None, 500)]);

    exec(&pool, "UPDATE transactions SET needs_pipeline = 1").await;
    run_pipeline(&pool, now()).await.unwrap();
    assert_eq!(transfers(&pool).await, []);

    // The real other side comes later. The rejected row isn't its rival.
    let real = [row("card", "2026-10-22", 500, "Payment Thank You")];
    sync(&pool, CARD, &real).await;
    assert_eq!(transfers(&pool).await, [pair("out", "card", "confirmed")]);
}

#[tokio::test]
async fn unmatching_a_strong_pair_doesnt_match_or_hold_it_again() {
    let (_dir, pool) = ledger().await;
    sync_all(&pool, &payment()).await;
    let id = only_transfer(&pool).await;
    unmatch_transfer(&pool, id, now()).await.unwrap();
    // Both say transfer, but a person said they aren't one, so neither waits for a partner.
    assert_eq!(transfers(&pool).await, []);
    assert_eq!(filed(&pool, "out").await, NONE);
    assert_eq!(filed(&pool, "in").await, NONE);
    assert_eq!(review_count(&pool).await.unwrap(), 2);
    run_pipeline(&pool, now()).await.unwrap();
    assert_eq!(transfers(&pool).await, []);
}

#[tokio::test]
async fn a_manual_candidate_keeps_its_category_until_its_confirmed() {
    for confirmed in [false, true] {
        let (_dir, pool) = ledger().await;
        let manual = add_manual_transaction(&pool, &entry(Lands::Category(2)), &author())
            .await
            .unwrap();
        sync(&pool, CARD, &payment()[1].1).await;
        let id = only_transfer(&pool).await;
        if confirmed {
            confirm_transfer(&pool, id, 1).await.unwrap();
        } else {
            reject_transfer(&pool, id, now()).await.unwrap();
        }
        let now_is: (Option<i64>, Option<String>) =
            sqlx::query_as("SELECT category_id, categorized_by FROM transactions WHERE id = ?")
                .bind(manual)
                .fetch_one(&pool)
                .await
                .unwrap();
        let expected = if confirmed {
            (None, "transfer")
        } else {
            (Some(2), "user")
        };
        assert_eq!(now_is, (expected.0, Some(expected.1.to_owned())));
    }
}

#[tokio::test]
async fn unmatching_a_typed_transfer_sends_both_rows_to_review() {
    let (_dir, pool) = ledger().await;
    add_manual_transaction(&pool, &entry(Lands::TransferWith(CARD)), &author())
        .await
        .unwrap();
    // Listed even alone, so it can be taken back.
    assert_eq!(on_screen(&pool).await, (0, 1));
    sync(&pool, CARD, &payment()[1].1).await;
    assert_eq!(on_screen(&pool).await, (0, 1));
    unmatch_transfer(&pool, only_transfer(&pool).await, now())
        .await
        .unwrap();
    assert_eq!(transfers(&pool).await, []);
    assert_eq!(review_count(&pool).await.unwrap(), 2);
}

#[tokio::test]
async fn a_row_actual_marked_transfer_isnt_categorized_after_a_rejection() {
    let (_dir, pool) = ledger().await;
    let id = candidate(&pool).await;
    exec(
        &pool,
        "INSERT INTO import_batches (id, format, file_name, added, matched, skipped)
           VALUES (1, 'actual', 'fake.zip', 0, 1, 0);
         INSERT INTO import_batch_rows
             (batch_id, transaction_id, outcome, import_ref, source_disposition)
           SELECT 1, id, 'matched', 'a', 'transfer' FROM transactions WHERE external_id = 'out';",
    )
    .await;
    reject_transfer(&pool, id, now()).await.unwrap();
    // Its payee's history would say Groceries.
    assert_eq!(filed(&pool, "out").await, NONE);
    let reason: String = sqlx::query_scalar(
        "SELECT categorization_reason FROM transactions WHERE external_id = 'out'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        reason,
        "marked Transfer in Actual, with no other side found"
    );
    assert_eq!(lone(&pool).await, ["out"]);
    assert_eq!(review_count(&pool).await.unwrap(), 1);
}

#[tokio::test]
async fn a_transfer_that_lost_a_leg_is_listed_first_and_can_be_unmatched() {
    let (_dir, pool) = ledger().await;
    let id = candidate(&pool).await;
    confirm_transfer(&pool, id, 1).await.unwrap();
    sync_all(
        &pool,
        &[
            (CHECKING, vec![row("a", "2026-10-21", -900, "Pmt")]),
            (CARD, vec![row("b", "2026-10-21", 900, "Pmt")]),
        ],
    )
    .await;
    let into = id_of(&pool, "in").await;
    delete_bank_row(&pool, into, 1, now()).await.unwrap();
    let matched = crate::transfers(&pool).await.unwrap().matched;
    assert_eq!(matched.len(), 2);
    assert!(matched[0].mismatch && !matched[1].mismatch);
    assert_eq!((matched[0].id, matched[0].to.as_ref()), (id, None));

    unmatch_transfer(&pool, id, now()).await.unwrap();
    assert_eq!(on_screen(&pool).await, (0, 1));
    assert_eq!(
        filed(&pool, "out").await,
        (Some(1), Some("history".to_owned()), None)
    );
}

#[tokio::test]
async fn a_rejection_outlives_a_merge_of_one_of_its_rows() {
    let (_dir, pool) = ledger().await;
    exec(
        &pool,
        "INSERT INTO transactions (id, account_id, date, amount_minor, raw_description, source,
             external_id, dedupe_key, possible_duplicate_of, sync_flag)
           VALUES (11, 1, '2026-10-20', -900, 'X', 'import', NULL, 'a', NULL, NULL),
                  (12, 1, '2026-10-20', -900, 'X', 'provider', 'out', 'b', 11, 'possible_duplicate'),
                  (13, 2, '2026-10-20', 900, 'Y', 'provider', 'in', 'c', NULL, NULL);
         INSERT INTO rejected_transfers VALUES (11, 13);",
    )
    .await;
    merge(&pool).await;
    let kept: Vec<(i64, i64)> = sqlx::query_as("SELECT * FROM rejected_transfers")
        .fetch_all(&pool)
        .await
        .unwrap();
    let out = id_of(&pool, "out").await;
    assert_eq!(kept, [(out, 13)]);
}

/// The bank ids of the lone legs on the Transfers screen.
async fn lone(pool: &SqlitePool) -> Vec<String> {
    let mut ids = Vec::new();
    for lone in crate::transfers(pool).await.unwrap().lone {
        ids.push(
            sqlx::query_scalar("SELECT external_id FROM transactions WHERE id = ?")
                .bind(lone.leg.transaction_id)
                .fetch_one(pool)
                .await
                .unwrap(),
        );
    }
    ids
}

const FUND: i64 = 4;

/// The ledger with a balances-only account, a payment waiting for its other side, and a row Actual
/// marked Transfer that names the fund.
async fn lone_legs() -> (tempfile::TempDir, SqlitePool) {
    let (dir, pool) = ledger().await;
    exec(
        &pool,
        "INSERT INTO accounts (id, name, type, role, has_transactions)
           VALUES (4, 'Demo Fund 0044', 'investment', 'tracking', 0);
         INSERT INTO import_batches (id, format, file_name, added, matched, skipped, imported_at)
           VALUES (1, 'actual', 'fake.zip', 1, 0, 0, '2026-10-21T09:00:00.000Z');
         INSERT INTO transactions (id, account_id, date, amount_minor, payee_id, raw_description,
             source, external_id, dedupe_key)
           VALUES (31, 1, '2026-06-10', -700, 1, 'TRANSFER TO DEMO FUND 0044', 'import', 'marked',
                   'a');
         INSERT INTO import_batch_rows
             (batch_id, transaction_id, outcome, import_ref, source_disposition)
           VALUES (1, 31, 'inserted', 'a', 'transfer');",
    )
    .await;
    categorize_leftovers(&pool, now()).await.unwrap();
    sync(&pool, CHECKING, &payment()[0].1).await;
    (dir, pool)
}

async fn make(pool: &SqlitePool, id: &str, other: i64) -> Result<(), MakeTransferError> {
    make_transfer(pool, id_of(pool, id).await, other, &author()).await
}

#[tokio::test]
async fn lone_legs_wait_for_the_household_and_are_never_matched_alone() {
    let (_dir, pool) = lone_legs().await;
    // Even one that names the balances-only account, and however often the pipeline runs.
    exec(
        &pool,
        "UPDATE transactions SET needs_pipeline = 1 WHERE id = 31",
    )
    .await;
    run_pipeline(&pool, now()).await.unwrap();
    assert_eq!(transfers(&pool).await, []);
    let shown = crate::transfers(&pool).await.unwrap().lone;
    let said: Vec<_> = shown
        .iter()
        .map(|l| (l.account.as_str(), l.leg.amount_minor, l.reason.as_deref()))
        .collect();
    assert_eq!(
        said,
        [
            (
                "Checking 0011",
                -900,
                Some("looks like a transfer, waiting for its other side until 2026-10-25")
            ),
            (
                "Checking 0011",
                -700,
                Some("marked Transfer in Actual, with no other side found")
            ),
        ]
    );
    assert_eq!(review_count(&pool).await.unwrap(), 0);
    // The waiting one counts as Uncategorized; the marked one is a Transfer candidate.
    assert_eq!(counted(&pool).await, [(None, -900)]);
    // Old, but its place is the Transfers screen, not Imported, uncategorized.
    let filter = crate::Filter {
        imported_uncategorized: true,
        ..crate::Filter::default()
    };
    let listed = crate::transactions(&pool, &filter, None, 10).await.unwrap();
    assert!(listed.transactions.is_empty(), "{listed:?}");
}

#[tokio::test]
async fn a_category_or_a_balances_only_account_resolves_a_lone_leg() {
    for id in ["marked", "out"] {
        for transfer in [false, true] {
            let (_dir, pool) = lone_legs().await;
            assert_eq!(lone(&pool).await, ["out", "marked"]);
            if transfer {
                make(&pool, id, FUND).await.unwrap();
                assert_eq!(
                    transfers(&pool).await,
                    [(Some(id.to_owned()), None, "confirmed".to_owned(), false)]
                );
                let (by, sides): (Option<String>, String) = sqlx::query_as(
                    "SELECT t.categorized_by, tr.from_account_id || ' ' || tr.to_account_id || ' '
                       || tr.matched_by || ' ' || tr.confirmed_by
                     FROM transfers tr JOIN transactions t ON t.id = tr.from_txn_id",
                )
                .fetch_one(&pool)
                .await
                .unwrap();
                assert_eq!((by.as_deref(), &*sides), (Some("transfer"), "1 4 manual 1"));
            } else {
                let decision = Decision {
                    category_id: 2,
                    user_id: 1,
                    display_name: "Alex",
                    at: now(),
                };
                set_category(&pool, id_of(&pool, id).await, &decision)
                    .await
                    .unwrap();
                assert_eq!(filed(&pool, id).await.0, Some(2));
            }
            let other = if id == "out" { "marked" } else { "out" };
            assert_eq!(lone(&pool).await, [other]);
            // Its wait's end doesn't bring it back.
            run_pipeline(&pool, at("2026-11-21T09:00:00Z"))
                .await
                .unwrap();
            assert!(!lone(&pool).await.contains(&id.to_owned()));
            assert_eq!(on_screen(&pool).await, (0, usize::from(transfer)));
        }
    }
}

#[tokio::test]
async fn unmatching_a_one_legged_transfer_lets_its_row_go() {
    let (_dir, pool) = lone_legs().await;
    make(&pool, "marked", FUND).await.unwrap();
    unmatch_transfer(&pool, only_transfer(&pool).await, now())
        .await
        .unwrap();
    assert_eq!(lone(&pool).await, ["out", "marked"]);
    // Unmatched since, so Review has nothing to take back.
    let undone = undo_review(&pool, 31, 1, now()).await;
    assert!(undone.is_err(), "{undone:?}");
}

#[tokio::test]
async fn a_transfer_made_in_review_takes_its_other_side_and_undo_gives_both_back() {
    let (_dir, pool) = ledger().await;
    let id = candidate(&pool).await;
    reject_transfer(&pool, id, now()).await.unwrap();
    let whole = "SELECT json_array(id, category_id, categorized_by, categorization_reason,
                   awaiting_transfer_until, needs_pipeline, updated_at, updated_by)
                 FROM transactions ORDER BY id";
    let before: Vec<String> = sqlx::query_scalar(whole).fetch_all(&pool).await.unwrap();

    // Money in: from the account. A person's word outweighs the rejection and the history's category.
    make(&pool, "in", CHECKING).await.unwrap();
    assert_eq!(transfers(&pool).await, [pair("out", "in", "confirmed")]);
    assert_eq!(filed(&pool, "out").await, leg());
    assert_eq!(review_count(&pool).await.unwrap(), 0);

    let into = id_of(&pool, "in").await;
    undo_review(&pool, into, 1, now()).await.unwrap();
    assert_eq!(transfers(&pool).await, []);
    let after: Vec<String> = sqlx::query_scalar(whole).fetch_all(&pool).await.unwrap();
    assert_eq!(after, before);
    run_pipeline(&pool, now()).await.unwrap();
    assert_eq!(transfers(&pool).await, []);
}

#[tokio::test]
async fn a_transfer_with_an_account_whose_side_comes_later_fills_in() {
    let (_dir, pool) = lone_legs().await;
    make(&pool, "out", CARD).await.unwrap();
    sync(&pool, CARD, &payment()[1].1).await;
    assert_eq!(transfers(&pool).await, [pair("out", "in", "confirmed")]);
    assert_eq!(on_screen(&pool).await, (0, 1));
}

#[tokio::test]
async fn only_an_undecided_row_becomes_a_transfer_with_another_account() {
    let (_dir, pool) = lone_legs().await;
    for account in [CHECKING, 99] {
        let refused = make(&pool, "out", account).await;
        assert!(
            matches!(refused, Err(MakeTransferError::NoSuchAccount)),
            "{refused:?}"
        );
    }
    let missing = make_transfer(&pool, 999, FUND, &author()).await;
    assert!(
        matches!(missing, Err(MakeTransferError::NotFound)),
        "{missing:?}"
    );
    make(&pool, "out", FUND).await.unwrap();
    // A leg already, and a categorized row.
    let past: i64 = sqlx::query_scalar("SELECT id FROM transactions WHERE dedupe_key = 'past'")
        .fetch_one(&pool)
        .await
        .unwrap();
    for id in [id_of(&pool, "out").await, past] {
        let refused = make_transfer(&pool, id, FUND, &author()).await;
        assert!(
            matches!(refused, Err(MakeTransferError::Decided)),
            "{refused:?}"
        );
    }
    assert_eq!(transfers(&pool).await.len(), 1);
}
