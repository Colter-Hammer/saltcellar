use std::fmt;
use std::str::FromStr;

use crate::Date;

/// A calendar month, `YYYY-MM`, in the years 1 to 9999.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct YearMonth(jiff::civil::Date);

/// Text that isn't a month written `YYYY-MM`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("expected a month as YYYY-MM, got {0:?}")]
pub struct MonthError(String);

impl YearMonth {
    /// The month `date` falls in.
    #[must_use]
    pub fn of(date: Date) -> Self {
        YearMonth(date.0.first_of_month())
    }

    #[must_use]
    pub fn first_day(self) -> Date {
        Date(self.0)
    }

    #[must_use]
    pub fn last_day(self) -> Date {
        Date(self.0.last_of_month())
    }

    /// The month `months` later (earlier when negative); `None` off the calendar.
    #[must_use]
    pub fn plus_months(self, months: i64) -> Option<YearMonth> {
        let index = self.index().checked_add(months)?;
        let year = i16::try_from(index.div_euclid(12)).ok()?;
        let month = i8::try_from(index.rem_euclid(12) + 1).ok()?;
        let first = Date::from_ymd(year, month, 1).ok()?;
        Some(YearMonth(first.0))
    }

    /// Months from `self` to `later`: negative when `later` is before it.
    #[must_use]
    pub fn months_until(self, later: YearMonth) -> i64 {
        later.index() - self.index()
    }

    fn index(self) -> i64 {
        i64::from(self.0.year()) * 12 + i64::from(self.0.month()) - 1
    }
}

/// Exactly `YYYY-MM`, as the database stores it.
impl FromStr for YearMonth {
    type Err = MonthError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        format!("{s}-01")
            .parse::<Date>()
            .map(YearMonth::of)
            .map_err(|_| MonthError(s.to_owned()))
    }
}

impl fmt::Display for YearMonth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}", self.0.year(), self.0.month())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn month(s: &str) -> YearMonth {
        s.parse().unwrap()
    }

    #[test]
    fn parses_and_prints_the_same_text() {
        for s in ["0001-01", "2026-02", "9999-12"] {
            assert_eq!(month(s).to_string(), s);
        }
    }

    #[test]
    fn rejects_anything_but_yyyy_mm() {
        for s in ["", "2026", "2026-13", "2026-1", "2026-01-01", "0000-01"] {
            assert_eq!(
                s.parse::<YearMonth>(),
                Err(MonthError(s.to_owned())),
                "{s:?}"
            );
        }
        assert_eq!(
            "soon".parse::<YearMonth>().unwrap_err().to_string(),
            "expected a month as YYYY-MM, got \"soon\""
        );
    }

    #[test]
    fn knows_its_first_and_last_days() {
        let leap = YearMonth::of("2028-02-17".parse().unwrap());
        assert_eq!(leap, month("2028-02"));
        assert_eq!(leap.first_day().to_string(), "2028-02-01");
        assert_eq!(leap.last_day().to_string(), "2028-02-29");
    }

    #[test]
    fn counts_and_moves_by_months() {
        assert_eq!(month("2026-11").plus_months(3), Some(month("2027-02")));
        assert_eq!(month("2026-01").plus_months(-1), Some(month("2025-12")));
        assert_eq!(month("0001-01").plus_months(-1), None);
        assert_eq!(month("9999-12").plus_months(1), None);
        assert_eq!(month("2026-01").plus_months(i64::MAX), None);
        assert_eq!(month("2026-11").months_until(month("2027-02")), 3);
        assert_eq!(month("2027-02").months_until(month("2026-11")), -3);
    }
}
