//! Budget windows, targets and pace (docs/spec/m4-budgets-reports.md#budgets). Pure: callers pass
//! what was spent and what day it is in the household timezone, so no screen works any of it out
//! again.
//!
//! Spending is positive here, and refunds can make it negative. Targets are zero or more.

use std::num::NonZeroU32;

use crate::{Date, Money, YearMonth};

/// Ahead of pace once the spent share is more than this many points past the elapsed share.
pub const AHEAD_OF_PACE_POINTS: u8 = 10;
/// The bar turns to the near-limit color from this share of the target, in percent.
pub const NEAR_LIMIT_PERCENT: u8 = 90;

/// When a budget's windows fall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Schedule {
    /// The first month of the first window.
    pub anchor: YearMonth,
    /// How long each window is, in months. 1 is a monthly budget.
    pub period_months: NonZeroU32,
    /// `false` for a one-time budget, which has exactly one window.
    pub repeats: bool,
}

impl Schedule {
    /// The window `month` falls in. `None` before the anchor month, after a one-time budget's
    /// window, or if the window would run past the end of the calendar.
    #[must_use]
    pub fn window(self, month: YearMonth) -> Option<Window> {
        let since_anchor = self.anchor.months_until(month);
        if since_anchor < 0 {
            return None;
        }
        let period = i64::from(self.period_months.get());
        let index = since_anchor / period;
        if index > 0 && !self.repeats {
            return None;
        }
        let first = self.anchor.plus_months(index * period)?;
        let last = first.plus_months(period - 1)?;
        Some(Window { first, last })
    }

    /// The window `month` falls in for a budget archived in `archived` (`None` if it wasn't): an
    /// archived budget has no window starting after that month. The one under way then stays whole.
    #[must_use]
    pub fn window_until(self, month: YearMonth, archived: Option<YearMonth>) -> Option<Window> {
        self.window(month)
            .filter(|window| archived.is_none_or(|last| window.first <= last))
    }

    /// Whether any month is in a window of both.
    #[must_use]
    pub fn overlaps(self, other: Schedule) -> bool {
        // A repeating budget has no last month.
        let ends_before = |one: Schedule, month: YearMonth| {
            !one.repeats && one.window(one.anchor).is_some_and(|only| only.last < month)
        };
        !ends_before(self, other.anchor) && !ends_before(other, self.anchor)
    }
}

/// One period a budget is judged over: whole months, `first` to `last`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub first: YearMonth,
    pub last: YearMonth,
}

impl Window {
    /// How much of the window has passed on `today`, a date in the household timezone. Today counts
    /// as passed: the first day is one day's share and the last day is the whole window.
    #[must_use]
    pub fn elapsed(self, today: Date) -> Elapsed {
        let first_day = self.first.first_day();
        let total = first_day.days_until(self.last.last_day()) + 1;
        let passed = (first_day.days_until(today) + 1).clamp(0, total);
        Elapsed {
            passed_days: passed.unsigned_abs(),
            total_days: total.unsigned_abs(),
        }
    }
}

/// The share of a window that has passed, kept as whole days so pace is judged exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Elapsed {
    pub passed_days: u32,
    pub total_days: u32,
}

impl Elapsed {
    /// From 0 (not started) to 1 (over): where the "today" tick goes on a bar.
    #[must_use]
    pub fn share(self) -> f64 {
        f64::from(self.passed_days) / f64::from(self.total_days)
    }
}

/// The target for the window starting at `window_start`: its override if it has one, else the
/// latest target effective at or before it. `None` if neither exists. Both lists are
/// `(month, target)` in any order: a target's month is the window it applies from, an override's
/// the one window it changes.
#[must_use]
pub fn target_for(
    window_start: YearMonth,
    targets: &[(YearMonth, Money)],
    overrides: &[(YearMonth, Money)],
) -> Option<Money> {
    let overridden = overrides.iter().find(|(month, _)| *month == window_start);
    let latest = || {
        targets
            .iter()
            .filter(|(from, _)| *from <= window_start)
            .max_by_key(|(from, _)| *from)
    };
    overridden.or_else(latest).map(|&(_, target)| target)
}

/// The status word, which follows pace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    OnTrack,
    AheadOfPace,
    Over,
}

/// The bar's color, which follows how much of the target is spent, whatever the date
/// (docs/spec/visual-system.md#budget-bars-milestone-4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarColor {
    Accent,
    NearLimit,
    Over,
}

/// `spent` against `target`, `elapsed` of the way through the window. With a zero target, any
/// spending is over and none is on track: there's no share to compare.
#[must_use]
pub fn status(spent: Money, target: Money, elapsed: Elapsed) -> Status {
    if spent > target {
        return Status::Over;
    }
    let (spent, target) = (i128::from(spent.minor()), i128::from(target.minor()));
    let passed = i128::from(elapsed.passed_days);
    let total = i128::from(elapsed.total_days);
    // spent / target - passed / total > points / 100, multiplied out to stay in whole numbers.
    let ahead =
        (spent * total - target * passed) * 100 > target * total * i128::from(AHEAD_OF_PACE_POINTS);
    if target > 0 && ahead {
        Status::AheadOfPace
    } else {
        Status::OnTrack
    }
}

/// The color of the bar for `spent` against `target`. A zero target with nothing spent isn't near
/// any limit.
#[must_use]
pub fn bar_color(spent: Money, target: Money) -> BarColor {
    if spent > target {
        return BarColor::Over;
    }
    let (spent, target) = (i128::from(spent.minor()), i128::from(target.minor()));
    if target > 0 && spent * 100 >= target * i128::from(NEAR_LIMIT_PERCENT) {
        BarColor::NearLimit
    } else {
        BarColor::Accent
    }
}

/// A budget's length and its current target, for the cap warning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit {
    pub period_months: NonZeroU32,
    pub target: Money,
}

/// The cap warning: the total of a group's monthly category targets, when it's more than the
/// group's monthly target. Multi-month category budgets are left out, and a multi-month group
/// budget is no monthly cap, so it never warns.
#[must_use]
pub fn cap_warning(group: Limit, categories: &[Limit]) -> Option<Money> {
    if group.period_months != NonZeroU32::MIN {
        return None;
    }
    let total = categories
        .iter()
        .filter(|category| category.period_months == NonZeroU32::MIN)
        .fold(0_i64, |sum, category| {
            sum.saturating_add(category.target.minor())
        });
    (total > group.target.minor()).then_some(Money::from_minor(total))
}

#[cfg(test)]
mod tests;
