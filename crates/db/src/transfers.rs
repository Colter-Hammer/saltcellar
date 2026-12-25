//! Stored transfers and their legs (docs/spec/m3-categorization-review.md#2-transfer-detection):
//! what `domain::transfers` finds is written here, and a pair whose leg changes or goes is taken
//! apart or flagged.
//!
//! A leg never has a category, except a manual row that is only a Transfer candidate *(agent)*: it
//! keeps the one typed with it until the household confirms.

use std::collections::BTreeSet;

use domain::transfers::{Account, Leg, Lone, Pair, Wait, detect};
use domain::{Date, Money};
use sqlx::SqliteConnection;

use crate::Error;

/// How far from a new row its partner's own rivals can be: twice the matcher's five days.
const REACH_DAYS: i32 = 10;

pub(crate) const MATCHED: &str = "matched transfer";
const SUGGESTED: &str = "possible transfer, not confirmed yet";

/// The transfer a row is a leg of.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LegOf {
    transfer: i64,
    /// The app, or a rule, paired them and no person has confirmed it, so the app may take it apart.
    pub(crate) automatic: bool,
    /// An Actual import linked them, and no person has confirmed it.
    imported: bool,
    /// The other leg, where it's in the app.
    pub(crate) other: Option<i64>,
}

/// The transfer row `id` is a leg of, if any.
pub(crate) async fn leg_of(
    tx: &mut SqliteConnection,
    id: i64,
) -> Result<Option<LegOf>, sqlx::Error> {
    sqlx::query_as!(
        LegOf,
        r#"SELECT id AS "transfer!: i64",
             (matched_by IN ('auto', 'rule') AND confirmed_by IS NULL) AS "automatic!: bool",
             (matched_by = 'import' AND confirmed_by IS NULL) AS "imported!: bool",
             CASE WHEN from_txn_id = ?1 THEN to_txn_id ELSE from_txn_id END AS "other?: i64"
           FROM transfers WHERE from_txn_id = ?1 OR to_txn_id = ?1"#,
        id
    )
    .fetch_optional(tx)
    .await
}

/// Takes apart the transfer row `id` is a leg of, whoever made it. Each leg with no category goes
/// through the pipeline again; one a person set stays as it is.
pub(crate) async fn unpair(tx: &mut SqliteConnection, id: i64) -> Result<(), sqlx::Error> {
    let Some(leg) = leg_of(&mut *tx, id).await? else {
        return Ok(());
    };
    sqlx::query!("DELETE FROM transfers WHERE id = ?", leg.transfer)
        .execute(&mut *tx)
        .await?;
    sqlx::query!(
        "UPDATE transactions
         SET categorized_by = NULL, categorization_reason = NULL, needs_pipeline = 1
         WHERE id IN (?, ?) AND category_id IS NULL AND categorized_by IS NOT 'user'",
        id,
        leg.other
    )
    .execute(tx)
    .await?;
    Ok(())
}

/// Row `id` is about to be deleted. An automatic pair comes apart and its other leg is detected
/// again; any other keeps its other leg and is flagged. A transfer with only this leg goes with it.
pub(crate) async fn leg_goes(tx: &mut SqliteConnection, id: i64) -> Result<(), sqlx::Error> {
    match leg_of(&mut *tx, id).await? {
        Some(leg) if leg.automatic => unpair(tx, id).await,
        Some(leg) if leg.other.is_some() => {
            sqlx::query!(
                "UPDATE transfers
                 SET from_txn_id = nullif(from_txn_id, ?1), to_txn_id = nullif(to_txn_id, ?1),
                     mismatch_flag = 1
                 WHERE id = ?2",
                id,
                leg.transfer
            )
            .execute(tx)
            .await?;
            Ok(())
        }
        _ => Ok(()),
    }
}

/// The import that brought row `id` is being undone: as [`leg_goes`], except that a pair an import
/// linked comes apart too.
pub(crate) async fn leg_undone(tx: &mut SqliteConnection, id: i64) -> Result<(), sqlx::Error> {
    match leg_of(&mut *tx, id).await? {
        Some(leg) if leg.imported => unpair(tx, id).await,
        _ => leg_goes(tx, id).await,
    }
}

/// A bank row has taken over manual row `id`. If the row was a Transfer candidate, the category it
/// brings is a person's on a bank row, which is never a leg, so the pair comes apart.
pub(crate) async fn adopted(tx: &mut SqliteConnection, id: i64) -> Result<(), sqlx::Error> {
    let categorized = sqlx::query_scalar!(
        r#"SELECT category_id IS NOT NULL AS "categorized!: bool" FROM transactions WHERE id = ?"#,
        id
    )
    .fetch_one(&mut *tx)
    .await?;
    match leg_of(&mut *tx, id).await? {
        Some(leg) if leg.automatic && categorized => unpair(tx, id).await,
        _ => Ok(()),
    }
}

/// Row `id`'s amount may have changed. A lone leg still waiting is detected again. An automatic pair whose amounts are no longer equal and
/// opposite comes apart, and both legs are detected again; any other is kept and flagged, until
/// they are again.
pub(crate) async fn leg_changed(tx: &mut SqliteConnection, id: i64) -> Result<(), sqlx::Error> {
    let Some(leg) = leg_of(&mut *tx, id).await? else {
        sqlx::query!(
            "UPDATE transactions SET needs_pipeline = 1
             WHERE id = ? AND awaiting_transfer_until IS NOT NULL",
            id
        )
        .execute(tx)
        .await?;
        return Ok(());
    };
    let Some(other) = leg.other else {
        return Ok(());
    };
    let differs = sqlx::query_scalar!(
        r#"SELECT sum(amount_minor) <> 0 AS "differs!: bool" FROM transactions WHERE id IN (?, ?)"#,
        id,
        other
    )
    .fetch_one(&mut *tx)
    .await?;
    if leg.automatic && differs {
        return unpair(tx, id).await;
    }
    sqlx::query!(
        "UPDATE transfers SET mismatch_flag = ? WHERE id = ?",
        differs,
        leg.transfer
    )
    .execute(tx)
    .await?;
    Ok(())
}

/// Fills the missing leg of each transfer a person or a rule made of one row (a manual row's
/// **Transfer to…**, Review's **Transfer**, **mark as transfer to**): the row in that account, equal and opposite and at most five days
/// apart, closest in date then oldest *(agent)*. A rule's never takes a row a person said isn't its other leg.
pub(crate) async fn fill_missing_legs(tx: &mut SqliteConnection) -> Result<(), Error> {
    let open = sqlx::query!(
        r#"SELECT tr.id AS "id!: i64", tr.from_txn_id IS NULL AS "out!: bool",
             CASE WHEN tr.from_txn_id IS NULL THEN tr.from_account_id
                  ELSE tr.to_account_id END AS "account_id!: i64",
             t.id AS "leg!: i64", t.date, t.amount_minor, tr.matched_by = 'rule' AS "by_rule!: bool"
           FROM transfers tr JOIN transactions t ON t.id = coalesce(tr.from_txn_id, tr.to_txn_id)
           WHERE (tr.from_txn_id IS NULL OR tr.to_txn_id IS NULL) AND tr.state = 'confirmed'
             AND tr.matched_by IN ('manual', 'rule')
           ORDER BY t.date, tr.id"#
    )
    .fetch_all(&mut *tx)
    .await?;
    for transfer in open {
        let found = sqlx::query_scalar!(
            r#"SELECT id AS "id!: i64" FROM v_possible_legs
               WHERE account_id = ?1 AND amount_minor = -?2 AND amount_minor <> 0 AND NOT manual
                 AND date BETWEEN date(?3, '-5 days') AND date(?3, '+5 days')
                 AND NOT (?4 AND EXISTS (SELECT 1 FROM rejected_transfers r
                                         WHERE (r.from_txn_id = ?5 AND r.to_txn_id = v_possible_legs.id)
                                            OR (r.to_txn_id = ?5 AND r.from_txn_id = v_possible_legs.id)))
               ORDER BY abs(julianday(date) - julianday(?3)), date, id LIMIT 1"#,
            transfer.account_id,
            transfer.amount_minor,
            transfer.date,
            transfer.by_rule,
            transfer.leg
        )
        .fetch_optional(&mut *tx)
        .await?;
        let Some(found) = found else { continue };
        sqlx::query!(
            "UPDATE transfers
             SET from_txn_id = CASE WHEN ?1 THEN ?2 ELSE from_txn_id END,
                 to_txn_id = CASE WHEN ?1 THEN to_txn_id ELSE ?2 END, mismatch_flag = 0
             WHERE id = ?3",
            transfer.out,
            found,
            transfer.id
        )
        .execute(&mut *tx)
        .await?;
        became_leg(tx, found, true).await?;
    }
    Ok(())
}

/// Looks for the transfers the rows `fresh` are legs of, among every row they could pair with, and
/// writes what it finds: a strong pair confirmed, a weak one as a Transfer candidate, and how long
/// a transfer-like row with no partner waits for one. The rows left for the rest of the pipeline
/// come back in order. The rows `not_legs` are left out, but one Actual marked Transfer still waits for
/// the household.
pub(crate) async fn find(
    tx: &mut SqliteConnection,
    fresh: &[i64],
    today: Date,
    not_legs: &[i64],
) -> Result<Vec<i64>, Error> {
    let mut legs = possible_legs(tx, fresh).await?;
    let is_fresh: BTreeSet<i64> = fresh.iter().copied().collect();
    let mut settled = BTreeSet::new();
    for leg in &legs {
        if leg.marked_transfer && not_legs.contains(&leg.id) && is_fresh.contains(&leg.id) {
            let wait_on = Lone {
                id: leg.id,
                wait: Wait::Household,
            };
            wait(tx, wait_on).await?;
            settled.insert(leg.id);
        }
    }
    legs.retain(|leg| !not_legs.contains(&leg.id));
    let accounts = accounts(tx).await?;
    let rejected = rejected(tx).await?;
    let found = detect(&legs, &accounts, &rejected, today);
    for (pairs, confirmed) in [(&found.strong, true), (&found.weak, false)] {
        for pair in pairs {
            // Two rows that were both here before had their turn.
            if is_fresh.contains(&pair.from) || is_fresh.contains(&pair.to) {
                write_pair(tx, *pair, confirmed).await?;
                settled.extend([pair.from, pair.to]);
            }
        }
    }
    for lone in found.lone.iter().filter(|l| is_fresh.contains(&l.id)) {
        wait(tx, *lone).await?;
        settled.insert(lone.id);
    }
    Ok(fresh
        .iter()
        .copied()
        .filter(|id| !settled.contains(id))
        .collect())
}

/// Every row that could pair with one of `fresh` or rival its partner, `fresh` itself included.
async fn possible_legs(tx: &mut SqliteConnection, fresh: &[i64]) -> Result<Vec<Leg>, Error> {
    let ids = serde_json::Value::from(fresh.to_vec()).to_string();
    let found = sqlx::query!(
        r#"WITH fresh AS (SELECT date, abs(amount_minor) AS size FROM transactions
                          WHERE id IN (SELECT value FROM json_each(?1)))
           SELECT id AS "id!: i64", account_id AS "account_id!: i64", date AS "date!: String",
             amount_minor AS "amount_minor!: i64", raw_description AS "raw_description!: String",
             pending AS "pending!: bool", manual AS "manual!: bool",
             marked_transfer AS "marked_transfer!: bool"
           FROM v_possible_legs
           WHERE date BETWEEN (SELECT date(min(date), ?2 || ' days') FROM fresh)
                          AND (SELECT date(max(date), ?3 || ' days') FROM fresh)
             AND abs(amount_minor) IN (SELECT size FROM fresh)"#,
        ids,
        -REACH_DAYS,
        REACH_DAYS
    )
    .fetch_all(tx)
    .await?;
    found
        .into_iter()
        .map(|row| {
            Ok(Leg {
                id: row.id,
                account_id: row.account_id,
                date: row.date.parse().map_err(|_| Error::Unreadable {
                    what: "a transaction date",
                    value: row.date.clone(),
                })?,
                amount: Money::from_minor(row.amount_minor),
                raw_description: row.raw_description,
                pending: row.pending,
                manual: row.manual,
                marked_transfer: row.marked_transfer,
            })
        })
        .collect()
}

/// The pairs the household said aren't transfers.
async fn rejected(tx: &mut SqliteConnection) -> Result<BTreeSet<Pair>, sqlx::Error> {
    Ok(sqlx::query_as!(
        Pair,
        r#"SELECT from_txn_id AS "from!: i64", to_txn_id AS "to!: i64" FROM rejected_transfers"#
    )
    .fetch_all(tx)
    .await?
    .into_iter()
    .collect())
}

/// Every household account, with the last four digits its name ends in, or else those of the name
/// the bank connection gives it *(agent)*.
async fn accounts(tx: &mut SqliteConnection) -> Result<Vec<Account>, sqlx::Error> {
    Ok(sqlx::query!(
        r#"SELECT a.id AS "id!: i64", a.name, c.provider_name AS "provider_name?"
           FROM accounts a LEFT JOIN connection_accounts c ON c.account_id = a.id"#
    )
    .fetch_all(tx)
    .await?
    .into_iter()
    .map(|account| Account {
        id: account.id,
        last_four: domain::ofx::last_four(&account.name).or_else(|| {
            account
                .provider_name
                .as_deref()
                .and_then(domain::ofx::last_four)
        }),
    })
    .collect())
}

/// Makes row `id` one leg of a transfer with account `other`, on login `user_id`'s word, or
/// a rule's when that's `None`: money out went from its account to the other, money in came from it. The other leg is empty until
/// [`fill_missing_legs`] finds it.
pub(crate) async fn write_one_leg(
    tx: &mut SqliteConnection,
    id: i64,
    other: i64,
    user_id: Option<i64>,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO transfers
           (from_account_id, to_account_id, from_txn_id, to_txn_id, matched_by, state, confirmed_by)
         SELECT iif(amount_minor < 0, account_id, ?1), iif(amount_minor < 0, ?1, account_id),
                iif(amount_minor < 0, id, NULL), iif(amount_minor < 0, NULL, id),
                iif(?2 IS NULL, 'rule', 'manual'), 'confirmed', ?2
         FROM transactions WHERE id = ?3",
        other,
        user_id,
        id
    )
    .execute(tx)
    .await?;
    Ok(())
}

async fn write_pair(
    tx: &mut SqliteConnection,
    pair: Pair,
    confirmed: bool,
) -> Result<(), sqlx::Error> {
    let state = if confirmed { "confirmed" } else { "suggested" };
    sqlx::query!(
        "INSERT INTO transfers
           (from_account_id, to_account_id, from_txn_id, to_txn_id, matched_by, state)
         SELECT f.account_id, t.account_id, f.id, t.id, 'auto', ?
         FROM transactions f, transactions t WHERE f.id = ? AND t.id = ?",
        state,
        pair.from,
        pair.to
    )
    .execute(&mut *tx)
    .await?;
    became_leg(&mut *tx, pair.from, confirmed).await?;
    became_leg(tx, pair.to, confirmed).await
}

/// Row `id` is now a leg: it loses the category the app gave it and waits for nothing. A manual
/// row keeps what was typed.
async fn became_leg(
    tx: &mut SqliteConnection,
    id: i64,
    confirmed: bool,
) -> Result<(), sqlx::Error> {
    let by = confirmed.then_some("transfer");
    let reason = if confirmed { MATCHED } else { SUGGESTED };
    sqlx::query!(
        "UPDATE transactions
         SET category_id = NULL, categorized_by = ?, categorization_reason = ?,
             awaiting_transfer_until = NULL
         WHERE id = ? AND categorized_by IS NOT 'user'",
        by,
        reason,
        id
    )
    .execute(tx)
    .await?;
    Ok(())
}

/// Keeps a lone leg out of the rest of the pipeline: on the Transfers screen, out of Review,
/// until its wait ends, or, for a row Actual marked Transfer, until the household decides.
async fn wait(tx: &mut SqliteConnection, lone: Lone) -> Result<(), sqlx::Error> {
    let (until, reason) = match lone.wait {
        Wait::Until(day) => (
            Some(day.to_string()),
            format!("looks like a transfer, waiting for its other side until {day}"),
        ),
        Wait::Household => (
            None,
            "marked Transfer in Actual, with no other side found".to_owned(),
        ),
    };
    sqlx::query!(
        "UPDATE transactions SET awaiting_transfer_until = ?, categorization_reason = ?
         WHERE id = ?",
        until,
        reason,
        lone.id
    )
    .execute(tx)
    .await?;
    Ok(())
}

#[cfg(test)]
#[path = "transfers_tests.rs"]
mod tests;
