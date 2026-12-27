//! How well the app categorizes on its own (docs/spec/m3-categorization-review.md#accuracy): of the
//! transactions it gave a category, how many a person later changed. It only reports: nothing
//! adjusts itself to these numbers.

use std::collections::BTreeMap;

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

/// How far back the recent numbers go.
pub const RECENT: SignedDuration = SignedDuration::from_hours(90 * 24);
/// More changed than this, in percent, is worth a warning.
pub const WARN_ABOVE_PERCENT: usize = 2;

/// What gave a transaction its category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    Rule,
    History,
}

/// A transaction the app categorized on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Applied {
    pub layer: Layer,
    /// When the app got the transaction, which is when it categorizes it.
    pub at: Timestamp,
    /// A person has it in another category now, or split it.
    pub changed: bool,
}

/// Transactions categorized, and how many of them were changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub applied: usize,
    pub changed: usize,
}

impl Counts {
    fn add(&mut self, row: Applied) {
        self.applied += 1;
        self.changed += usize::from(row.changed);
    }

    /// Whether more than [`WARN_ABOVE_PERCENT`] were changed.
    #[must_use]
    pub fn worth_a_warning(self) -> bool {
        self.changed * 100 > self.applied * WARN_ABOVE_PERCENT
    }
}

/// The counts of a calendar month.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Month {
    pub year: i16,
    /// 1 to 12.
    pub month: i8,
    pub counts: Counts,
}

/// What the accuracy page says about the categories the app gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Both layers together, over the last [`RECENT`].
    pub recent: Counts,
    pub recent_rule: Counts,
    pub recent_history: Counts,
    /// Every month with any, oldest first.
    pub months: Vec<Month>,
}

/// Counts `rows` as of `now`, with months in timezone `tz`.
#[must_use]
pub fn report(rows: &[Applied], now: Timestamp, tz: &TimeZone) -> Report {
    let (mut recent, mut recent_rule, mut recent_history) = <(Counts, Counts, Counts)>::default();
    let mut months: BTreeMap<(i16, i8), Counts> = BTreeMap::new();
    for &row in rows {
        let day = row.at.to_zoned(tz.clone()).date();
        months
            .entry((day.year(), day.month()))
            .or_default()
            .add(row);
        if row.at >= now - RECENT {
            recent.add(row);
            match row.layer {
                Layer::Rule => recent_rule.add(row),
                Layer::History => recent_history.add(row),
            }
        }
    }
    Report {
        recent,
        recent_rule,
        recent_history,
        months: months
            .into_iter()
            .map(|((year, month), counts)| Month {
                year,
                month,
                counts,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn applied(layer: Layer, at: &str, changed: bool) -> Applied {
        Applied {
            layer,
            at: at.parse().unwrap(),
            changed,
        }
    }

    fn counts(applied: usize, changed: usize) -> Counts {
        Counts { applied, changed }
    }

    #[test]
    fn it_counts_the_last_ninety_days_by_layer_and_every_month() {
        let now = "2026-10-28T12:00:00Z".parse().unwrap();
        let rows = [
            applied(Layer::Rule, "2026-10-01T12:00:00Z", true),
            applied(Layer::Rule, "2026-10-02T12:00:00Z", false),
            applied(Layer::History, "2026-07-30T12:00:00Z", false),
            applied(Layer::History, "2026-07-30T11:59:59Z", true),
            // Still September in Chicago.
            applied(Layer::History, "2026-10-01T04:59:00Z", false),
        ];
        let tz = TimeZone::get("America/Chicago").unwrap();
        let month = |month, counts| Month {
            year: 2026,
            month,
            counts,
        };
        assert_eq!(
            report(&rows, now, &tz),
            Report {
                recent: counts(4, 1),
                recent_rule: counts(2, 1),
                recent_history: counts(2, 0),
                months: vec![
                    month(7, counts(2, 1)),
                    month(9, counts(1, 0)),
                    month(10, counts(2, 1)),
                ],
            }
        );
    }

    #[test]
    fn it_warns_only_above_two_percent() {
        assert!(!counts(0, 0).worth_a_warning());
        assert!(!counts(100, 2).worth_a_warning());
        assert!(counts(100, 3).worth_a_warning());
        assert!(counts(99, 2).worth_a_warning());
    }
}
