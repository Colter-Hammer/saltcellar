//! The household's rules (docs/spec/m3-categorization-review.md#4-rules): stored as JSON conditions
//! and actions (docs/spec/schema.sql), read back as `domain::rules`. The pipeline applies them.

use std::collections::HashMap;

use domain::Money;
use domain::categories::Name;
use domain::rules::{Action, Condition, Direction, Pattern, Rule, RuleSet};
use serde_json::{Value, json};
use sqlx::SqliteConnection;

use crate::{Error, SqlitePool};

/// A rule as the household sees it.
#[derive(Debug, Clone)]
pub struct StoredRule {
    pub rule: Rule,
    /// The pipeline skips a disabled one.
    pub enabled: bool,
}

/// What a person makes a rule of. `domain::rules::check_conditions` and `check_actions` say whether
/// it makes sense; this only finds out whether what it names exists.
#[derive(Debug, Clone, Copy)]
pub struct NewRule<'a> {
    pub name: &'a Name,
    pub conditions: &'a [Condition],
    pub actions: &'a [Action],
}

#[derive(Debug, thiserror::Error)]
pub enum RuleError {
    #[error("there's no such rule")]
    NotFound,
    /// A condition names a payee or account (which of the two it says) that doesn't exist.
    #[error("a condition names no such {0}")]
    MissingInConditions(&'static str),
    /// As above, for an action's category, payee, tag or account.
    #[error("an action names no such {0}")]
    MissingInActions(&'static str),
    #[error(transparent)]
    Db(#[from] Error),
}

impl From<sqlx::Error> for RuleError {
    fn from(error: sqlx::Error) -> Self {
        RuleError::Db(Error::Sqlx(error))
    }
}

/// Every rule, disabled ones included, in the order they're tried.
///
/// # Errors
/// If the database fails or holds a rule the app can't read.
pub async fn rules(pool: &SqlitePool) -> Result<Vec<StoredRule>, Error> {
    let mut conn = pool.acquire().await?;
    let stored = load(&mut conn, false).await?;
    let enabled: HashMap<i64, bool> = stored.iter().map(|s| (s.rule.id, s.enabled)).collect();
    let ordered = RuleSet::new(stored.into_iter().map(|stored| stored.rule).collect());
    Ok(ordered
        .rules()
        .iter()
        .map(|rule| StoredRule {
            rule: rule.clone(),
            enabled: enabled.get(&rule.id).copied().unwrap_or_default(),
        })
        .collect())
}

/// The rules the pipeline tries.
///
/// # Errors
/// If the database fails or holds a rule the app can't read.
pub(crate) async fn enabled(tx: &mut SqliteConnection) -> Result<RuleSet, Error> {
    let stored = load(tx, true).await?;
    Ok(RuleSet::new(
        stored.into_iter().map(|stored| stored.rule).collect(),
    ))
}

/// Every rule, disabled ones included, oldest first.
///
/// # Errors
/// If the database fails or holds a rule the app can't read.
pub(crate) async fn all(tx: &mut SqliteConnection) -> Result<Vec<Rule>, Error> {
    let stored = load(tx, false).await?;
    Ok(stored.into_iter().map(|stored| stored.rule).collect())
}

async fn load(tx: &mut SqliteConnection, enabled_only: bool) -> Result<Vec<StoredRule>, Error> {
    sqlx::query!(
        r#"SELECT id AS "id!: i64", name, priority, enabled AS "enabled!: bool", conditions, actions
           FROM rules WHERE enabled OR NOT ? ORDER BY id"#,
        enabled_only
    )
    .fetch_all(tx)
    .await?
    .into_iter()
    .map(|row| {
        Ok(StoredRule {
            rule: Rule {
                id: row.id,
                name: row.name,
                priority: row.priority,
                conditions: read_conditions(&row.conditions)?,
                actions: read_actions(&row.actions)?,
            },
            enabled: row.enabled,
        })
    })
    .collect()
}

/// Adds a rule, enabled, made by login `user_id`. Resolves to its id.
///
/// # Errors
/// [`RuleError::MissingInConditions`], [`RuleError::MissingInActions`], or if the database fails.
pub async fn create_rule(
    pool: &SqlitePool,
    rule: NewRule<'_>,
    user_id: i64,
) -> Result<i64, RuleError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let id = insert(&mut tx, rule, user_id).await?;
    tx.commit().await?;
    Ok(id)
}

/// [`create_rule`], in the caller's transaction.
///
/// # Errors
/// As [`create_rule`].
pub(crate) async fn insert(
    tx: &mut SqliteConnection,
    rule: NewRule<'_>,
    user_id: i64,
) -> Result<i64, RuleError> {
    check_refs(tx, rule).await?;
    let name = rule.name.as_str();
    let conditions = conditions_json(rule.conditions);
    let actions = actions_json(rule.actions);
    let id = sqlx::query_scalar!(
        r#"INSERT INTO rules (name, conditions, actions, created_by) VALUES (?, ?, ?, ?)
           RETURNING id AS "id!: i64""#,
        name,
        conditions,
        actions,
        user_id
    )
    .fetch_one(tx)
    .await?;
    Ok(id)
}

/// Replaces rule `id`'s name, conditions and actions; it stays enabled or disabled. What it did to
/// earlier rows stays.
///
/// # Errors
/// [`RuleError::NotFound`], or as [`create_rule`]; nothing changes then.
pub async fn update_rule(pool: &SqlitePool, id: i64, rule: NewRule<'_>) -> Result<(), RuleError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query_scalar!("SELECT id FROM rules WHERE id = ?", id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(RuleError::NotFound)?;
    check_refs(&mut tx, rule).await?;
    let name = rule.name.as_str();
    let conditions = conditions_json(rule.conditions);
    let actions = actions_json(rule.actions);
    sqlx::query!(
        "UPDATE rules SET name = ?, conditions = ?, actions = ? WHERE id = ?",
        name,
        conditions,
        actions,
        id
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Turns rule `id` on or off; false if there's no such rule.
///
/// # Errors
/// If the database fails.
pub async fn set_rule_enabled(pool: &SqlitePool, id: i64, enabled: bool) -> Result<bool, Error> {
    let done = sqlx::query!("UPDATE rules SET enabled = ? WHERE id = ?", enabled, id)
        .execute(pool)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// Deletes rule `id`; false if there's no such rule. What it did to earlier rows stays.
///
/// # Errors
/// If the database fails.
pub async fn delete_rule(pool: &SqlitePool, id: i64) -> Result<bool, Error> {
    let done = sqlx::query!("DELETE FROM rules WHERE id = ?", id)
        .execute(pool)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// Payee `from` is being merged into `into`: the rules that name it name the other.
///
/// # Errors
/// If the database fails or holds a rule the app can't read.
pub(crate) async fn repoint_payee(
    tx: &mut SqliteConnection,
    from: i64,
    into: i64,
) -> Result<(), Error> {
    for StoredRule { mut rule, .. } in load(tx, false).await? {
        if !rename(&mut rule.conditions, &mut rule.actions, from, into) {
            continue;
        }
        let conditions = conditions_json(&rule.conditions);
        let actions = actions_json(&rule.actions);
        sqlx::query!(
            "UPDATE rules SET conditions = ?, actions = ? WHERE id = ?",
            conditions,
            actions,
            rule.id
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// Makes what names payee `from` name `into`; false if nothing does.
pub(crate) fn rename(
    conditions: &mut [Condition],
    actions: &mut [Action],
    from: i64,
    into: i64,
) -> bool {
    let mut names_it = false;
    for condition in conditions {
        if let Condition::PayeeIs(payee) = condition
            && *payee == from
        {
            *payee = into;
            names_it = true;
        }
    }
    for action in actions {
        if let Action::RenamePayee(payee) = action
            && *payee == from
        {
            *payee = into;
            names_it = true;
        }
    }
    names_it
}

/// Whether everything the rule names exists.
async fn check_refs(tx: &mut SqliteConnection, rule: NewRule<'_>) -> Result<(), RuleError> {
    for condition in rule.conditions {
        let (what, id) = match condition {
            Condition::PayeeIs(id) => ("payee", *id),
            Condition::AccountIs(id) => ("account", *id),
            _ => continue,
        };
        if !exists(tx, what, id).await? {
            return Err(RuleError::MissingInConditions(what));
        }
    }
    for action in rule.actions {
        let (what, id) = match action {
            Action::SetCategory(id) => ("category", *id),
            Action::RenamePayee(id) => ("payee", *id),
            Action::AddTag(id) => ("tag", *id),
            Action::MarkTransferTo(id) => ("account", *id),
            Action::SendToReview => continue,
        };
        if !exists(tx, what, id).await? {
            return Err(RuleError::MissingInActions(what));
        }
    }
    Ok(())
}

async fn exists(tx: &mut SqliteConnection, what: &str, id: i64) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT CASE ?1
             WHEN 'payee' THEN EXISTS (SELECT 1 FROM payees WHERE id = ?2)
             WHEN 'account' THEN EXISTS (SELECT 1 FROM accounts WHERE id = ?2)
             WHEN 'category' THEN EXISTS (SELECT 1 FROM categories WHERE id = ?2)
             WHEN 'tag' THEN EXISTS (SELECT 1 FROM tags WHERE id = ?2)
             ELSE 0 END AS "exists!: bool""#,
        what,
        id
    )
    .fetch_one(tx)
    .await
}

pub(crate) fn conditions_json(conditions: &[Condition]) -> String {
    let stored: Vec<Value> = conditions
        .iter()
        .map(|condition| {
            let (field, op, value) = match condition {
                Condition::PayeeIs(id) => ("payee_id", "is", json!(id)),
                Condition::DescriptionContains(text) => {
                    ("raw_description", "contains", json!(text))
                }
                Condition::DescriptionMatches(pattern) => {
                    ("raw_description", "matches", json!(pattern.as_str()))
                }
                Condition::AmountIs(amount) => ("amount_minor", "is", json!(amount.minor())),
                Condition::AmountBetween(a, b) => {
                    ("amount_minor", "between", json!([a.minor(), b.minor()]))
                }
                Condition::AmountDirection(Direction::In) => ("amount_minor", "sign", json!("in")),
                Condition::AmountDirection(Direction::Out) => {
                    ("amount_minor", "sign", json!("out"))
                }
                Condition::AccountIs(id) => ("account_id", "is", json!(id)),
                Condition::BankCategoryIs(text) => ("bank_category", "is", json!(text)),
                Condition::BankCategoryContains(text) => ("bank_category", "contains", json!(text)),
            };
            json!({ "field": field, "op": op, "value": value })
        })
        .collect();
    Value::from(stored).to_string()
}

pub(crate) fn actions_json(actions: &[Action]) -> String {
    let stored: Vec<Value> = actions
        .iter()
        .map(|action| match action {
            Action::SetCategory(id) => json!({ "set_category": id }),
            Action::RenamePayee(id) => json!({ "rename_payee": id }),
            Action::SendToReview => json!({ "send_to_review": true }),
            Action::AddTag(id) => json!({ "add_tag": id }),
            Action::MarkTransferTo(id) => json!({ "mark_transfer_to": id }),
        })
        .collect();
    Value::from(stored).to_string()
}

/// Conditions as [`conditions_json`] stored them.
pub(crate) fn read_conditions(text: &str) -> Result<Vec<Condition>, Error> {
    read(text, "a rule's conditions", condition)
}

/// Actions as [`actions_json`] stored them.
pub(crate) fn read_actions(text: &str) -> Result<Vec<Action>, Error> {
    read(text, "a rule's actions", action)
}

/// The stored JSON array `text`, each element read by `one`.
fn read<T>(
    text: &str,
    what: &'static str,
    one: impl Fn(&Value) -> Option<T>,
) -> Result<Vec<T>, Error> {
    serde_json::from_str::<Vec<Value>>(text)
        .ok()
        .and_then(|stored| stored.iter().map(one).collect())
        .ok_or_else(|| Error::Unreadable {
            what,
            value: text.to_owned(),
        })
}

fn condition(stored: &Value) -> Option<Condition> {
    let value = stored.get("value")?;
    let text = || value.as_str().map(str::to_owned);
    let field = stored.get("field")?.as_str()?;
    let op = stored.get("op")?.as_str()?;
    Some(match (field, op) {
        ("payee_id", "is") => Condition::PayeeIs(value.as_i64()?),
        ("raw_description", "contains") => Condition::DescriptionContains(text()?),
        ("raw_description", "matches") => {
            Condition::DescriptionMatches(Pattern::new(value.as_str()?).ok()?)
        }
        ("amount_minor", "is") => Condition::AmountIs(Money::from_minor(value.as_i64()?)),
        ("amount_minor", "between") => match value.as_array()?.as_slice() {
            [a, b] => Condition::AmountBetween(
                Money::from_minor(a.as_i64()?),
                Money::from_minor(b.as_i64()?),
            ),
            _ => return None,
        },
        ("amount_minor", "sign") => Condition::AmountDirection(match value.as_str()? {
            "in" => Direction::In,
            "out" => Direction::Out,
            _ => return None,
        }),
        ("account_id", "is") => Condition::AccountIs(value.as_i64()?),
        ("bank_category", "is") => Condition::BankCategoryIs(text()?),
        ("bank_category", "contains") => Condition::BankCategoryContains(text()?),
        _ => return None,
    })
}

fn action(stored: &Value) -> Option<Action> {
    let stored = stored.as_object()?;
    let (kind, value) = stored.iter().next()?;
    if stored.len() != 1 {
        return None;
    }
    Some(match kind.as_str() {
        "set_category" => Action::SetCategory(value.as_i64()?),
        "rename_payee" => Action::RenamePayee(value.as_i64()?),
        "send_to_review" if value.as_bool()? => Action::SendToReview,
        "add_tag" => Action::AddTag(value.as_i64()?),
        "mark_transfer_to" => Action::MarkTransferTo(value.as_i64()?),
        _ => return None,
    })
}

#[cfg(test)]
#[path = "rules_tests.rs"]
mod tests;
