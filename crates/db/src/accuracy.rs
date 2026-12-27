//! What the accuracy page counts (docs/spec/m3-categorization-review.md#accuracy).

use domain::accuracy::{Applied, Layer};
use jiff::Timestamp;

use crate::{Error, SqlitePool, parse_stamp, stamp};

/// How often a transaction decided in Review got the first category suggested.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Picks {
    /// Decided with a suggestion there.
    pub shown: u32,
    pub picked: u32,
}

/// Every transaction the app gave a category on its own. Its layer is the one that did so last,
/// before any person changed it.
///
/// # Errors
/// If the database fails or holds a time it can't read.
pub async fn auto_applied(pool: &SqlitePool) -> Result<Vec<Applied>, Error> {
    // A person's first change of an app's category says what that was; put back since, it was right.
    // A split row has no category, whether or not the app's was deleted since.
    let rows = sqlx::query!(
        r#"SELECT t.created_at, coalesce(f.previous_by, t.categorized_by) = 'rule' AS "rule!: bool",
             (f.id IS NOT NULL AND (t.category_id IS NULL
                OR t.category_id IS NOT f.previous_category_id)) AS "changed!: bool"
           FROM transactions t
           LEFT JOIN categorization_feedback f ON f.id =
             (SELECT min(first.id) FROM categorization_feedback first
              WHERE first.transaction_id = t.id AND first.previous_by IN ('rule', 'history'))
           WHERE f.id IS NOT NULL OR t.categorized_by IN ('rule', 'history')"#
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok(Applied {
                layer: if row.rule {
                    Layer::Rule
                } else {
                    Layer::History
                },
                at: parse_stamp(row.created_at)?,
                changed: row.changed,
            })
        })
        .collect()
}

/// How often history's first suggestion, then the classifier's, was picked in Review since `since`.
/// Splits and transfers don't count.
///
/// # Errors
/// If the database fails.
pub async fn review_picks(pool: &SqlitePool, since: Timestamp) -> Result<(Picks, Picks), Error> {
    let since = stamp(since);
    let rows = sqlx::query!(
        r#"SELECT top_suggestion_by = 'classifier' AS "classifier!: bool",
             count(*) AS "shown!: u32",
             count(*) FILTER (WHERE final_category_id = top_suggestion_id) AS "picked!: u32"
           FROM categorization_feedback
           WHERE top_suggestion_id IS NOT NULL AND created_at >= ?
           GROUP BY top_suggestion_by"#,
        since
    )
    .fetch_all(pool)
    .await?;
    let of = |classifier| {
        rows.iter()
            .find(|row| row.classifier == classifier)
            .map_or_else(Picks::default, |row| Picks {
                shown: row.shown,
                picked: row.picked,
            })
    };
    Ok((of(false), of(true)))
}
