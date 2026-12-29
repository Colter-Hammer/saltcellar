//! Income, spending, saved and left over by month
//! (docs/spec/m4-budgets-reports.md#cash-flow-definitions).

use std::collections::BTreeMap;

use domain::categories::GroupKind;
use domain::{Date, Money, YearMonth};
use sqlx::SqliteConnection;

use crate::categories::Group;
use crate::spending::{GroupSpending, monthly_lines, tally};
use crate::{Error, SqlitePool};

/// Income, spending, saved and left over for each month of a range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashFlowReport {
    /// Every month from the first day's to the last day's, oldest first.
    pub months: Vec<CashFlowMonth>,
}

/// One month's cash flow and its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashFlowMonth {
    pub month: YearMonth,
    /// Lines in income-group categories, in their original sign.
    pub income: Money,
    /// Lines in expense-group categories plus Uncategorized, sign flipped.
    pub spending: Money,
    /// Net money moved from budgeted into tracking accounts; money out of tracking is negative.
    pub saved: Money,
    /// Income − Spending − Saved.
    pub left_over: Money,
    /// Each income category with a line this month, in the categories' order.
    pub income_categories: Vec<IncomeCategory>,
    /// The spending groups with a line this month, in the categories' order.
    pub spending_groups: Vec<GroupSpending>,
    /// `None` if no line this month is without a category.
    pub uncategorized: Option<Money>,
}

/// One income category's net amount in a month.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomeCategory {
    pub category_id: i64,
    pub group_id: i64,
    pub name: String,
    pub amount: Money,
}

/// Cash flow from `from` to `to`, both included, for every month they touch.
///
/// # Errors
/// If the database fails, holds something the app can't read, or amounts too large to add up.
pub async fn cash_flow(pool: &SqlitePool, from: Date, to: Date) -> Result<CashFlowReport, Error> {
    // One transaction, so all the figures are from one moment.
    let mut tx = pool.begin().await?;
    let groups = crate::categories::load_groups(&mut tx).await?;
    let lines = monthly_lines(&mut tx, from, to).await?;
    let saved = load_saved(&mut tx, from, to).await?;

    let mut by_month: BTreeMap<YearMonth, BTreeMap<Option<i64>, Money>> = BTreeMap::new();
    for ((category, month), spent) in lines {
        by_month.entry(month).or_default().insert(category, spent);
    }

    let first = YearMonth::of(from);
    let last = YearMonth::of(to);
    let count = first.months_until(last) + 1;
    let mut months = Vec::new();
    for offset in 0..count {
        let month = first.plus_months(offset).ok_or_else(|| Error::Unreadable {
            what: "a month",
            value: format!("{first} plus {offset} months"),
        })?;
        let month_lines = by_month.remove(&month).unwrap_or_default();
        let saved = saved.get(&month).copied().unwrap_or(Money::ZERO);
        months.push(month_report(&groups, month, &month_lines, saved)?);
    }
    Ok(CashFlowReport { months })
}

fn month_report(
    groups: &[Group],
    month: YearMonth,
    lines: &BTreeMap<Option<i64>, Money>,
    saved: Money,
) -> Result<CashFlowMonth, Error> {
    let spending = tally(groups, lines).ok_or_else(|| overflow(month))?;
    let mut income = Money::ZERO;
    let mut income_categories = Vec::new();
    for group in groups
        .iter()
        .filter(|group| group.kind == GroupKind::Income)
    {
        for category in &group.categories {
            let Some(spent) = lines.get(&Some(category.id)) else {
                continue;
            };
            let amount = spent.checked_neg().ok_or_else(|| overflow(month))?;
            income = income.checked_add(amount).ok_or_else(|| overflow(month))?;
            income_categories.push(IncomeCategory {
                category_id: category.id,
                group_id: group.id,
                name: category.name.clone(),
                amount,
            });
        }
    }
    let left_over = income
        .checked_sub(spending.total)
        .and_then(|left| left.checked_sub(saved))
        .ok_or_else(|| overflow(month))?;
    Ok(CashFlowMonth {
        month,
        income,
        spending: spending.total,
        saved,
        left_over,
        income_categories,
        spending_groups: spending.groups,
        uncategorized: spending.uncategorized,
    })
}

async fn load_saved(
    conn: &mut SqliteConnection,
    from: Date,
    to: Date,
) -> Result<BTreeMap<YearMonth, Money>, Error> {
    let (first, last) = (from.to_string(), to.to_string());
    let rows = sqlx::query!(
        r#"SELECT substr(date, 1, 7) AS "month!: String", saved_minor AS "saved!: i64"
           FROM v_saved_lines WHERE date BETWEEN ? AND ?"#,
        first,
        last
    )
    .fetch_all(conn)
    .await?;
    let mut saved: BTreeMap<YearMonth, Money> = BTreeMap::new();
    for row in rows {
        let month = crate::budgets::month(&row.month)?;
        let entry = saved.entry(month).or_insert(Money::ZERO);
        *entry = entry
            .checked_add(Money::from_minor(row.saved))
            .ok_or_else(|| overflow(month))?;
    }
    Ok(saved)
}

fn overflow(month: YearMonth) -> Error {
    Error::Unreadable {
        what: "amounts too large to add up",
        value: month.to_string(),
    }
}
