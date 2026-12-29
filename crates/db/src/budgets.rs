//! Budgets and their targets (docs/spec/m4-budgets-reports.md#budgets). The window and target
//! arithmetic is `domain::budgets`.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;

use domain::budgets::{Limit, Schedule, Window, cap_warning, target_for};
use domain::{Money, YearMonth};
use sqlx::SqliteConnection;

use crate::{Error, SqlitePool};

/// A budget with its whole target history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Budget {
    pub id: i64,
    pub subject: BudgetSubject,
    /// The group it caps, or the one its category is in now.
    pub group_id: i64,
    /// Whether that group is for spending: a removed budget's category may have moved to income.
    pub spending: bool,
    pub schedule: Schedule,
    /// The month it was removed in; `None` while active.
    pub archived_month: Option<YearMonth>,
    /// `(window start, target)`: each applies from its window on. In month order.
    pub targets: Vec<(YearMonth, Money)>,
    /// `(window start, target)`: each changes its one window. In month order.
    pub overrides: Vec<(YearMonth, Money)>,
}

impl Budget {
    /// The window `month` falls in, if the budget has one then.
    #[must_use]
    pub fn window_in(&self, month: YearMonth) -> Option<Window> {
        self.schedule.window_until(month, self.archived_month)
    }

    /// The target of the window `month` falls in; `None` if the budget has no window then.
    #[must_use]
    pub fn target_in(&self, month: YearMonth) -> Option<Money> {
        let window = self.window_in(month)?;
        target_for(window.first, &self.targets, &self.overrides)
    }
}

/// What a budget is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BudgetSubject {
    Category(i64),
    Group(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewBudget {
    pub subject: BudgetSubject,
    pub schedule: Schedule,
    pub target: Money,
}

/// Which windows a new target is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppliesTo {
    /// The window named and every later one.
    FromNowOn,
    /// The window named only.
    ThisWindow,
}

/// A group whose monthly category targets add up to more than its own, in one month.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapWarning {
    pub group_id: i64,
    pub group_target: Money,
    pub categories_target: Money,
}

#[derive(Debug, thiserror::Error)]
pub enum BudgetError {
    #[error("there's no such budget")]
    NotFound,
    #[error("there's no such group or category")]
    NoSuchSubject,
    #[error("budgets are for expense groups and categories only")]
    Income,
    /// An active budget for the same group or category shares a month with the new one.
    #[error("an active budget already covers some of those months")]
    Overlap { name: String, existing: Schedule },
    #[error("the budget was removed")]
    Archived,
    #[error("no window of the budget starts in that month")]
    NotAWindow,
    #[error(transparent)]
    Db(#[from] Error),
}

impl From<sqlx::Error> for BudgetError {
    fn from(error: sqlx::Error) -> Self {
        BudgetError::Db(Error::Sqlx(error))
    }
}

/// The budgets that count in `month`, one per group or category at most: of those with a window
/// then, the newest, as a removed budget may share months with its replacement. A category now in
/// income has none *(agent)*.
#[must_use]
pub fn budgets_in(budgets: &[Budget], month: YearMonth) -> Vec<&Budget> {
    // Oldest first, so a newer one takes the older's place.
    let newest: BTreeMap<_, _> = budgets
        .iter()
        .filter(|budget| budget.spending && budget.target_in(month).is_some())
        .map(|budget| (budget.subject, budget))
        .collect();
    newest.into_values().collect()
}

/// Every budget, removed ones included, oldest first. [`budgets_in`] picks a month's.
///
/// # Errors
/// If the database fails or holds a month or period the app can't read.
pub async fn budgets(pool: &SqlitePool) -> Result<Vec<Budget>, Error> {
    // One transaction, so the targets belong to the budgets read.
    let mut tx = pool.begin().await?;
    load(&mut tx).await
}

/// Adds a budget, its first target applying from its first window.
///
/// # Errors
/// [`BudgetError::NoSuchSubject`], [`BudgetError::Income`] or [`BudgetError::Overlap`]; otherwise
/// only if the database fails.
pub async fn create_budget(pool: &SqlitePool, new: NewBudget) -> Result<i64, BudgetError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let (category_id, group_id) = match new.subject {
        BudgetSubject::Category(id) => (Some(id), None),
        BudgetSubject::Group(id) => (None, Some(id)),
    };
    let subject = sqlx::query!(
        r#"SELECT c.name AS "name!: String", g.kind AS "kind!: String"
             FROM categories c JOIN category_groups g ON g.id = c.group_id WHERE c.id = ?1
           UNION ALL
           SELECT name, kind FROM category_groups WHERE id = ?2"#,
        category_id,
        group_id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(BudgetError::NoSuchSubject)?;
    if subject.kind != "expense" {
        return Err(BudgetError::Income);
    }
    let existing = load(&mut tx).await?.into_iter().find(|budget| {
        budget.subject == new.subject
            && budget.archived_month.is_none()
            && budget.schedule.overlaps(new.schedule)
    });
    if let Some(budget) = existing {
        return Err(BudgetError::Overlap {
            name: subject.name,
            existing: budget.schedule,
        });
    }

    let anchor = new.schedule.anchor.to_string();
    let period = i64::from(new.schedule.period_months.get());
    let id = sqlx::query_scalar!(
        r#"INSERT INTO budgets (category_id, group_id, period_months, anchor_month, repeats)
           VALUES (?, ?, ?, ?, ?) RETURNING id AS "id!: i64""#,
        category_id,
        group_id,
        period,
        anchor,
        new.schedule.repeats
    )
    .fetch_one(&mut *tx)
    .await?;
    let target = new.target.minor();
    sqlx::query!(
        "INSERT INTO budget_targets (budget_id, effective_from, target_minor) VALUES (?, ?, ?)",
        id,
        anchor,
        target
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(id)
}

/// Sets the target of the window starting at `window_start`, alone or with every later one.
///
/// [`AppliesTo::FromNowOn`] also drops the targets set to start later and the named window's
/// override, so the new amount is what that window and those after it get; overrides of later
/// windows stay *(agent)*.
///
/// # Errors
/// [`BudgetError::NotFound`], [`BudgetError::Archived`] or [`BudgetError::NotAWindow`]; otherwise
/// only if the database fails.
pub async fn change_budget_target(
    pool: &SqlitePool,
    id: i64,
    applies_to: AppliesTo,
    window_start: YearMonth,
    target: Money,
) -> Result<(), BudgetError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let budget = load(&mut tx)
        .await?
        .into_iter()
        .find(|budget| budget.id == id)
        .ok_or(BudgetError::NotFound)?;
    if budget.archived_month.is_some() {
        return Err(BudgetError::Archived);
    }
    let window = budget.schedule.window(window_start);
    if window.is_none_or(|window| window.first != window_start) {
        return Err(BudgetError::NotAWindow);
    }
    let month = window_start.to_string();
    let target = target.minor();
    match applies_to {
        AppliesTo::FromNowOn => {
            sqlx::query!(
                "DELETE FROM budget_targets WHERE budget_id = ? AND effective_from > ?",
                id,
                month
            )
            .execute(&mut *tx)
            .await?;
            sqlx::query!(
                "DELETE FROM budget_overrides WHERE budget_id = ? AND window_start = ?",
                id,
                month
            )
            .execute(&mut *tx)
            .await?;
            sqlx::query!(
                "INSERT INTO budget_targets (budget_id, effective_from, target_minor)
                 VALUES (?, ?, ?)
                 ON CONFLICT DO UPDATE SET target_minor = excluded.target_minor",
                id,
                month,
                target
            )
            .execute(&mut *tx)
            .await?;
        }
        AppliesTo::ThisWindow => {
            sqlx::query!(
                "INSERT INTO budget_overrides (budget_id, window_start, target_minor)
                 VALUES (?, ?, ?)
                 ON CONFLICT DO UPDATE SET target_minor = excluded.target_minor",
                id,
                month,
                target
            )
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

/// Removes a budget as of `month`: it keeps its windows up to the one under way then. One already
/// removed stays as it was.
///
/// # Errors
/// [`BudgetError::NotFound`]; otherwise only if the database fails.
pub async fn archive_budget(
    pool: &SqlitePool,
    id: i64,
    month: YearMonth,
) -> Result<(), BudgetError> {
    let month = month.to_string();
    let updated = sqlx::query!(
        "UPDATE budgets SET archived_month = coalesce(archived_month, ?) WHERE id = ?",
        month,
        id
    )
    .execute(pool)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(BudgetError::NotFound);
    }
    Ok(())
}

/// The cap warnings of `month`, by group. Removed budgets don't count, so removing one clears the
/// warning it caused *(agent)*.
#[must_use]
pub fn cap_warnings(budgets: &[Budget], month: YearMonth) -> Vec<CapWarning> {
    let mut groups = BTreeMap::new();
    let mut categories: BTreeMap<i64, Vec<Limit>> = BTreeMap::new();
    for budget in budgets.iter().filter(|b| b.archived_month.is_none()) {
        let Some(target) = budget.target_in(month) else {
            continue;
        };
        let limit = Limit {
            period_months: budget.schedule.period_months,
            target,
        };
        match budget.subject {
            BudgetSubject::Group(_) => {
                groups.insert(budget.group_id, limit);
            }
            BudgetSubject::Category(_) => {
                categories.entry(budget.group_id).or_default().push(limit);
            }
        }
    }
    groups
        .into_iter()
        .filter_map(|(group_id, group)| {
            let limits = categories.get(&group_id).map_or(&[][..], Vec::as_slice);
            cap_warning(group, limits).map(|categories_target| CapWarning {
                group_id,
                group_target: group.target,
                categories_target,
            })
        })
        .collect()
}

/// The first month from `from` on in which `group_id` is over its cap, with its warning.
#[must_use]
pub fn first_cap_warning(
    budgets: &[Budget],
    group_id: i64,
    from: YearMonth,
) -> Option<(YearMonth, CapWarning)> {
    // A group's totals only change where an active budget starts or changes its target, and after
    // an override.
    let changes = budgets
        .iter()
        .filter(|b| b.group_id == group_id && b.archived_month.is_none())
        .flat_map(|b| {
            let set = b
                .targets
                .iter()
                .chain(&b.overrides)
                .map(|&(month, _)| month);
            let after = b
                .overrides
                .iter()
                .filter_map(|&(month, _)| month.plus_months(1));
            set.chain(after)
        });
    let months: BTreeSet<_> = changes.filter(|month| *month > from).collect();
    std::iter::once(from).chain(months).find_map(|month| {
        cap_warnings(budgets, month)
            .into_iter()
            .find(|warning| warning.group_id == group_id)
            .map(|warning| (month, warning))
    })
}

/// [`budgets`], as part of a wider read or a write.
pub(crate) async fn load(conn: &mut SqliteConnection) -> Result<Vec<Budget>, Error> {
    let rows = sqlx::query!(
        r#"SELECT b.id AS "id!: i64", b.category_id, b.group_id,
                  coalesce(b.group_id, c.group_id) AS "in_group!: i64",
                  g.kind = 'expense' AS "spending!: bool",
                  b.period_months, b.anchor_month, b.repeats AS "repeats: bool", b.archived_month
           FROM budgets b
           LEFT JOIN categories c ON c.id = b.category_id
           JOIN category_groups g ON g.id = coalesce(b.group_id, c.group_id)
           ORDER BY b.id"#
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut targets = amounts(
        sqlx::query_as!(
            Amount,
            "SELECT budget_id, effective_from AS month, target_minor FROM budget_targets
             ORDER BY effective_from"
        )
        .fetch_all(&mut *conn)
        .await?,
    )?;
    let mut overrides = amounts(
        sqlx::query_as!(
            Amount,
            "SELECT budget_id, window_start AS month, target_minor FROM budget_overrides
             ORDER BY window_start"
        )
        .fetch_all(&mut *conn)
        .await?,
    )?;
    rows.into_iter()
        .map(|row| {
            let subject = match (row.category_id, row.group_id) {
                (Some(id), _) => BudgetSubject::Category(id),
                // The table's CHECK: one of the two is set.
                (None, _) => BudgetSubject::Group(row.in_group),
            };
            let period_months = u32::try_from(row.period_months)
                .ok()
                .and_then(NonZeroU32::new)
                .ok_or_else(|| Error::Unreadable {
                    what: "a budget period",
                    value: row.period_months.to_string(),
                })?;
            Ok(Budget {
                id: row.id,
                subject,
                group_id: row.in_group,
                spending: row.spending,
                schedule: Schedule {
                    anchor: month(&row.anchor_month)?,
                    period_months,
                    repeats: row.repeats,
                },
                archived_month: row.archived_month.as_deref().map(month).transpose()?,
                targets: targets.remove(&row.id).unwrap_or_default(),
                overrides: overrides.remove(&row.id).unwrap_or_default(),
            })
        })
        .collect()
}

struct Amount {
    budget_id: i64,
    month: String,
    target_minor: i64,
}

/// Each budget's `(month, target)` pairs, in the rows' order.
fn amounts(rows: Vec<Amount>) -> Result<BTreeMap<i64, Vec<(YearMonth, Money)>>, Error> {
    let mut by_budget: BTreeMap<i64, Vec<_>> = BTreeMap::new();
    for row in rows {
        by_budget
            .entry(row.budget_id)
            .or_default()
            .push((month(&row.month)?, Money::from_minor(row.target_minor)));
    }
    Ok(by_budget)
}

pub(crate) fn month(text: &str) -> Result<YearMonth, Error> {
    text.parse().map_err(|_| Error::Unreadable {
        what: "a month",
        value: text.to_owned(),
    })
}
