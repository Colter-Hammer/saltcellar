//! What was spent over a range of days, by group and category
//! (docs/spec/m4-budgets-reports.md#reports).

use std::collections::BTreeMap;

use domain::categories::GroupKind;
use domain::{Date, Money, YearMonth};
use sqlx::SqliteConnection;

use crate::categories::Group;
use crate::{Error, SqlitePool};

/// Spending over a range of days: positive is spent, refunds and money in can make it negative.
/// Every expense or uncategorized line in the range is in exactly one row, so the rows add up to
/// [`total`](SpendingReport::total).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpendingReport {
    /// The expense groups with a line in the range, in order, hidden ones included.
    pub groups: Vec<GroupSpending>,
    /// The lines without a category; `None` if there are none.
    pub uncategorized: Option<Money>,
    pub total: Money,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupSpending {
    pub id: i64,
    pub name: String,
    pub spent: Money,
    /// Its categories with a line in the range, in order.
    pub categories: Vec<CategorySpending>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategorySpending {
    pub id: i64,
    pub name: String,
    pub spent: Money,
}

/// Expense and income lines by category and month, over `from` to `to`, both included. Amounts
/// are positive for spending and negative for money in, as for [`SpendingReport`].
pub(crate) async fn monthly_lines(
    conn: &mut SqliteConnection,
    from: Date,
    to: Date,
) -> Result<BTreeMap<(Option<i64>, YearMonth), Money>, Error> {
    let (first, last) = (from.to_string(), to.to_string());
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
        .collect()
}

/// What was spent from `from` to `to`, both included.
///
/// # Errors
/// If the database fails, holds something the app can't read, or amounts too large to add up.
pub async fn spending(pool: &SqlitePool, from: Date, to: Date) -> Result<SpendingReport, Error> {
    // One transaction, so a line's category is among the groups read.
    let mut tx = pool.begin().await?;
    let groups = crate::categories::load_groups(&mut tx).await?;
    let monthly = monthly_lines(&mut tx, from, to).await?;
    let mut lines: BTreeMap<Option<i64>, Money> = BTreeMap::new();
    for ((category, _), spent) in monthly {
        let entry = lines.entry(category).or_insert(Money::ZERO);
        *entry = entry.checked_add(spent).ok_or_else(|| Error::Unreadable {
            what: "amounts too large to add up",
            value: format!("{from} to {to}"),
        })?;
    }
    tally(&groups, &lines).ok_or_else(|| Error::Unreadable {
        what: "amounts too large to add up",
        value: format!("{from} to {to}"),
    })
}

/// `None` if the amounts overflow.
pub(crate) fn tally(
    groups: &[Group],
    lines: &BTreeMap<Option<i64>, Money>,
) -> Option<SpendingReport> {
    let uncategorized = lines.get(&None).copied();
    let mut total = uncategorized.unwrap_or(Money::ZERO);
    let mut shown = Vec::new();
    for group in groups
        .iter()
        .filter(|group| group.kind == GroupKind::Expense)
    {
        let categories: Vec<_> = group
            .categories
            .iter()
            .filter_map(|category| {
                Some(CategorySpending {
                    id: category.id,
                    name: category.name.clone(),
                    spent: *lines.get(&Some(category.id))?,
                })
            })
            .collect();
        if categories.is_empty() {
            continue;
        }
        let spent = Money::checked_sum(categories.iter().map(|category| category.spent))?;
        total = total.checked_add(spent)?;
        shown.push(GroupSpending {
            id: group.id,
            name: group.name.clone(),
            spent,
            categories,
        });
    }
    Some(SpendingReport {
        groups: shown,
        uncategorized,
        total,
    })
}
