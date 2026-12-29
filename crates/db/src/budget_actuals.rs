//! What was spent against each budget of a month (docs/spec/m4-budgets-reports.md#budgets).
//!
//! Every expense or uncategorized line of the month lands in exactly one of the month's
//! [`total`](BudgetMonth::total), [`not_budgeted`](BudgetMonth::not_budgeted),
//! [`multi_month`](BudgetMonth::multi_month) and [`uncategorized`](BudgetMonth::uncategorized).

use std::collections::BTreeMap;

use domain::budgets::Window;
use domain::categories::GroupKind;
use domain::{Money, YearMonth};
use sqlx::SqliteConnection;

use crate::budgets::{Budget, BudgetSubject, budgets_in};
use crate::categories::Group;
use crate::{Error, SqlitePool};

/// A month of budgets with what was spent. Spending is positive; refunds can make it negative.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetMonth {
    /// Every expense group in order, hidden ones included.
    pub groups: Vec<GroupActual>,
    /// `(target, spent)` of the monthly budgets: each group's, or its categories' where it has
    /// none. `None` in a month without a monthly budget.
    pub total: Option<(Money, Money)>,
    /// The month's expense spending that no budget covers.
    pub not_budgeted: Money,
    /// The month's spending that only multi-month budgets cover.
    pub multi_month: Money,
    /// The month's spending without a category yet.
    pub uncategorized: Money,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupActual {
    pub id: i64,
    pub name: String,
    pub icon: Option<String>,
    pub hidden: bool,
    /// The month's spending, leaving out categories budgeted over multi-month windows.
    pub month_spent: Money,
    pub budget: Option<Actual>,
    /// Its budgeted categories in order, hidden ones included.
    pub categories: Vec<CategoryActual>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategoryActual {
    pub id: i64,
    pub name: String,
    pub hidden: bool,
    pub budget: Actual,
}

/// A budget against what was spent in its own window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Actual {
    pub budget_id: i64,
    /// 1 is monthly.
    pub period_months: u32,
    pub window: Window,
    pub target: Money,
    pub spent: Money,
}

/// The budgets that count in `month`, with what was spent.
///
/// # Errors
/// If the database fails, holds something the app can't read, or amounts too large to add up.
pub async fn budget_month(pool: &SqlitePool, month: YearMonth) -> Result<BudgetMonth, Error> {
    // One transaction, so a line's category is among the groups read.
    let mut tx = pool.begin().await?;
    let groups = crate::categories::load_groups(&mut tx).await?;
    let budgets = crate::budgets::load(&mut tx).await?;
    let counted: BTreeMap<_, _> = budgets_in(&budgets, month)
        .into_iter()
        .filter_map(|budget| Some((budget.subject, Counted::new(budget, month)?)))
        .collect();
    let windows = counted.values().map(|budget| budget.window);
    let range = windows.fold(only(month), |range, window| Window {
        first: range.first.min(window.first),
        last: range.last.max(window.last),
    });
    let spending = Spending::load(&mut tx, range).await?;
    tally(&groups, &counted, &spending, month).ok_or_else(|| Error::Unreadable {
        what: "amounts too large to add up",
        value: month.to_string(),
    })
}

/// A budget in the window that counts.
struct Counted {
    id: i64,
    period_months: u32,
    window: Window,
    target: Money,
}

impl Counted {
    fn new(budget: &Budget, month: YearMonth) -> Option<Self> {
        Some(Counted {
            id: budget.id,
            period_months: budget.schedule.period_months.get(),
            window: budget.window_in(month)?,
            target: budget.target_in(month)?,
        })
    }

    fn monthly(&self) -> bool {
        self.period_months == 1
    }

    fn with(&self, spent: Money) -> Actual {
        Actual {
            budget_id: self.id,
            period_months: self.period_months,
            window: self.window,
            target: self.target,
            spent,
        }
    }
}

/// `None` if the amounts overflow.
fn tally(
    groups: &[Group],
    budgets: &BTreeMap<BudgetSubject, Counted>,
    spending: &Spending,
    month: YearMonth,
) -> Option<BudgetMonth> {
    let this_month = only(month);
    let mut targets = Vec::new();
    let mut covered = Money::ZERO;
    let mut not_budgeted = Money::ZERO;
    let mut multi_month = Money::ZERO;
    let mut shown = Vec::new();
    for group in groups
        .iter()
        .filter(|group| group.kind == GroupKind::Expense)
    {
        let cap = budgets.get(&BudgetSubject::Group(group.id));
        let capped_monthly = cap.is_some_and(Counted::monthly);
        let mut month_spent = Money::ZERO;
        let mut categories = Vec::new();
        for category in &group.categories {
            let limit = budgets.get(&BudgetSubject::Category(category.id));
            let limited_monthly = limit.is_some_and(Counted::monthly);
            let spent = spending.of(Some(category.id), this_month)?;
            let own_window = limit.is_some() && !limited_monthly;
            if !own_window {
                month_spent = month_spent.checked_add(spent)?;
            }
            let bucket = if own_window {
                &mut multi_month
            } else if capped_monthly || limited_monthly {
                &mut covered
            } else if cap.is_some() {
                &mut multi_month
            } else {
                &mut not_budgeted
            };
            *bucket = bucket.checked_add(spent)?;
            if let Some(limit) = limit {
                if limited_monthly && !capped_monthly {
                    targets.push(limit.target);
                }
                categories.push(CategoryActual {
                    id: category.id,
                    name: category.name.clone(),
                    hidden: category.hidden,
                    budget: limit.with(spending.of(Some(category.id), limit.window)?),
                });
            }
        }
        let budget = match cap {
            Some(cap) if capped_monthly => {
                targets.push(cap.target);
                Some(cap.with(month_spent))
            }
            // A cap over several months takes in all its group's spending: only a monthly one
            // leaves the multi-month categories out *(agent)*.
            Some(cap) => {
                let mut spent = Money::ZERO;
                for category in &group.categories {
                    spent = spent.checked_add(spending.of(Some(category.id), cap.window)?)?;
                }
                Some(cap.with(spent))
            }
            None => None,
        };
        shown.push(GroupActual {
            id: group.id,
            name: group.name.clone(),
            icon: group.icon.clone(),
            hidden: group.hidden,
            month_spent,
            budget,
            categories,
        });
    }
    let total = if targets.is_empty() {
        None
    } else {
        Some((Money::checked_sum(targets)?, covered))
    };
    Some(BudgetMonth {
        groups: shown,
        total,
        not_budgeted,
        multi_month,
        uncategorized: spending.of(None, this_month)?,
    })
}

fn only(month: YearMonth) -> Window {
    Window {
        first: month,
        last: month,
    }
}

/// Spending by category and month. Windows are whole months, so that's all they need.
struct Spending(BTreeMap<(Option<i64>, YearMonth), Money>);

impl Spending {
    async fn load(conn: &mut SqliteConnection, range: Window) -> Result<Self, Error> {
        let first = range.first.first_day().to_string();
        let last = range.last.last_day().to_string();
        let rows = sqlx::query!(
            r#"SELECT category_id AS "category_id?: i64", substr(date, 1, 7) AS "month!: String",
                      -SUM(amount_minor) AS "spent!: i64"
               FROM v_category_lines WHERE date BETWEEN ? AND ?
               GROUP BY 1, 2"#,
            first,
            last
        )
        .fetch_all(conn)
        .await?;
        rows.into_iter()
            .map(|row| {
                let month = crate::budgets::month(&row.month)?;
                Ok(((row.category_id, month), Money::from_minor(row.spent)))
            })
            .collect::<Result<_, Error>>()
            .map(Spending)
    }

    /// What a category (`None`: no category) spent in `window`; `None` if it overflows.
    fn of(&self, category: Option<i64>, window: Window) -> Option<Money> {
        let months = (category, window.first)..=(category, window.last);
        Money::checked_sum(self.0.range(months).map(|(_, spent)| *spent))
    }
}
