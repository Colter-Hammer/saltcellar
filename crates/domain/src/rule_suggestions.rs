//! When the app proposes a rule (docs/spec/m3-categorization-review.md#rule-suggestions): the
//! first three triggers, which come from how a payee's transactions were categorized.
//!
//! Pure: the caller loads what happened to the payee. A proposal is only that; a person makes
//! the rule.

use crate::Money;
use crate::history_vote::ReviewMode;
use crate::rules::Condition;

/// How many corrections to one category make a rule worth proposing.
const CORRECTIONS: usize = 2;
/// How many picks in a row, all the same, do for an always-review payee.
pub const PICKS_IN_A_ROW: usize = 5;
/// How many rows each side of an amount split needs *(agent)*: with fewer, two categories often
/// fall apart by amount by chance.
const ROWS_A_SIDE: usize = 3;

/// Why a rule is proposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// The payee was corrected to the same category twice.
    RepeatedCorrection,
    /// The payee's categories split cleanly by amount.
    AmountPattern,
    /// An always-review payee got the same category 5 times in a row. Accepting also stops
    /// always reviewing it, since no rule reaches an always-review payee's rows.
    ConsistentReviewPick,
}

impl Trigger {
    /// As stored.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Trigger::RepeatedCorrection => "repeated_correction",
            Trigger::AmountPattern => "amount_pattern",
            Trigger::ConsistentReviewPick => "consistent_review_pick",
        }
    }
}

/// A rule to propose: set `category` when `conditions` all match.
#[derive(Debug, Clone)]
pub struct Proposal {
    pub trigger: Trigger,
    pub conditions: Vec<Condition>,
    pub category: i64,
}

/// What happened to a payee's transactions. Categories are ids.
#[derive(Debug, Clone, Copy)]
pub struct Evidence<'a> {
    pub payee: i64,
    pub mode: ReviewMode,
    /// The category each corrected transaction was corrected to and still has, oldest first.
    pub corrections: &'a [i64],
    /// What the transactions a person last decided are in now, newest first; `None` for one
    /// that's split.
    pub picks: &'a [Option<i64>],
    /// Every categorized or split transaction's amount and category; `None` for a split one.
    pub rows: &'a [(Money, Option<i64>)],
}

/// The rules to propose for a payee, all from one trigger. An amount split gives two, the narrower
/// first; the second is its "otherwise", so it makes no sense without it. Repeated corrections give
/// one for each category, of which only one is to be offered: the first the household hasn't
/// dismissed. A clean split goes before repeated corrections *(agent)*: one category for the whole
/// payee would undo it.
#[must_use]
pub fn propose(evidence: &Evidence<'_>) -> Vec<Proposal> {
    let whole_payee = |trigger, category| Proposal {
        trigger,
        conditions: vec![Condition::PayeeIs(evidence.payee)],
        category,
    };
    if evidence.mode == ReviewMode::Always {
        return same_pick(evidence.picks)
            .map(|category| whole_payee(Trigger::ConsistentReviewPick, category))
            .into_iter()
            .collect();
    }
    if let Some(split) = amount_split(evidence.rows) {
        let mut narrow = whole_payee(Trigger::AmountPattern, split.smaller);
        narrow.conditions.push(split.range);
        return vec![narrow, whole_payee(Trigger::AmountPattern, split.larger)];
    }
    repeated(evidence.corrections)
        .into_iter()
        .map(|category| whole_payee(Trigger::RepeatedCorrection, category))
        .collect()
}

/// The categories corrected to often enough, the one corrected to last first *(agent)*.
fn repeated(corrections: &[i64]) -> Vec<i64> {
    let mut often = Vec::new();
    for category in corrections.iter().rev() {
        let times = corrections.iter().filter(|c| *c == category).count();
        if times >= CORRECTIONS && !often.contains(category) {
            often.push(*category);
        }
    }
    often
}

/// The category of the newest picks, if enough of them in a row have the same one.
fn same_pick(picks: &[Option<i64>]) -> Option<i64> {
    let last = picks.get(..PICKS_IN_A_ROW)?;
    let first = *last.first()?;
    first.filter(|_| last.iter().all(|pick| *pick == first))
}

struct AmountSplit {
    /// The smaller amounts, in the direction the money went.
    range: Condition,
    smaller: i64,
    larger: i64,
}

/// How exactly two categories fall on either side of an amount, all rows going the same way and
/// none split.
fn amount_split(rows: &[(Money, Option<i64>)]) -> Option<AmountSplit> {
    let (first_amount, first) = *rows.first()?;
    let first = first?;
    let out = first_amount.is_negative();
    let mut one = Vec::new();
    let mut other = Vec::new();
    let mut second = None;
    for (amount, category) in rows {
        let category = (*category)?;
        if amount.is_zero() || amount.is_negative() != out {
            return None;
        }
        let size = amount.minor().unsigned_abs();
        if category == first {
            one.push(size);
        } else if category == *second.get_or_insert(category) {
            other.push(size);
        } else {
            return None;
        }
    }
    let second = second?;
    if one.len().min(other.len()) < ROWS_A_SIDE {
        return None;
    }
    let ends = |sizes: &[u64]| Some((*sizes.iter().min()?, *sizes.iter().max()?));
    let ((one_min, one_max), (other_min, other_max)) = (ends(&one)?, ends(&other)?);
    let (smaller, larger, below, above) = if one_max < other_min {
        (first, second, one_max, other_min)
    } else if other_max < one_min {
        (second, first, other_max, one_min)
    } else {
        return None;
    };
    // "Under $10": from the smallest amount there is to one short of the boundary.
    let last = i64::try_from(round_between(below, above) - 1).ok()?;
    let range = if out {
        Condition::AmountBetween(Money::from_minor(-last), Money::from_minor(-1))
    } else {
        Condition::AmountBetween(Money::from_minor(1), Money::from_minor(last))
    };
    Some(AmountSplit {
        range,
        smaller,
        larger,
    })
}

/// The roundest number above `below` and at most `above`, which is more; of equally round ones,
/// the nearest to halfway *(agent)*.
fn round_between(below: u64, above: u64) -> u64 {
    let mut step = 1_000_000_000_000_000_000;
    while above / step == below / step {
        step /= 10;
    }
    let halfway = below + (above - below) / 2;
    let nearest = (halfway + step / 2) / step;
    nearest.clamp(below / step + 1, above / step) * step
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAYEE: i64 = 9;
    const COFFEE: i64 = 1;
    const GAS: i64 = 2;
    const FOOD: i64 = 3;

    const NOTHING: Evidence<'_> = Evidence {
        payee: PAYEE,
        mode: ReviewMode::Auto,
        corrections: &[],
        picks: &[],
        rows: &[],
    };

    /// `(trigger, conditions, category)` of each proposal, the conditions as Rust writes them.
    fn proposed(evidence: &Evidence<'_>) -> Vec<(Trigger, String, i64)> {
        propose(evidence)
            .into_iter()
            .map(|p| (p.trigger, format!("{:?}", p.conditions), p.category))
            .collect()
    }

    fn whole_payee(trigger: Trigger, category: i64) -> (Trigger, String, i64) {
        (trigger, "[PayeeIs(9)]".to_owned(), category)
    }

    fn rows(category: i64, amounts: &[i64]) -> Vec<(Money, Option<i64>)> {
        amounts
            .iter()
            .map(|minor| (Money::from_minor(*minor), Some(category)))
            .collect()
    }

    #[test]
    fn triggers_are_stored_by_name() {
        let names = [
            Trigger::RepeatedCorrection,
            Trigger::AmountPattern,
            Trigger::ConsistentReviewPick,
        ]
        .map(Trigger::as_str);
        assert_eq!(
            names,
            [
                "repeated_correction",
                "amount_pattern",
                "consistent_review_pick"
            ]
        );
    }

    #[test]
    fn two_corrections_to_the_same_category_propose_it() {
        let after = |corrections: &[i64]| {
            proposed(&Evidence {
                corrections,
                ..NOTHING
            })
        };
        let gas = [whole_payee(Trigger::RepeatedCorrection, GAS)];
        assert_eq!(after(&[]), []);
        assert_eq!(after(&[GAS, COFFEE]), []);
        assert_eq!(after(&[GAS, COFFEE, GAS]), gas);
        assert_eq!(after(&[GAS, GAS, COFFEE]), gas);
        let coffee = whole_payee(Trigger::RepeatedCorrection, COFFEE);
        assert_eq!(
            after(&[COFFEE, COFFEE, GAS, GAS]),
            [gas[0].clone(), coffee],
            "the newer first"
        );
    }

    #[test]
    fn five_same_picks_in_a_row_propose_it_for_an_always_review_payee_only() {
        let after = |mode, picks: &[Option<i64>]| {
            proposed(&Evidence {
                mode,
                picks,
                ..NOTHING
            })
        };
        let always = ReviewMode::Always;
        let gas = [whole_payee(Trigger::ConsistentReviewPick, GAS)];
        assert_eq!(after(always, &[Some(GAS); 4]), []);
        assert_eq!(after(always, &[Some(GAS); 5]), gas);
        assert_eq!(after(ReviewMode::Auto, &[Some(GAS); 5]), []);
        let mut picks = [Some(GAS); 6];
        picks[5] = Some(COFFEE);
        assert_eq!(after(always, &picks), gas, "an older one doesn't count");
        picks[4] = Some(COFFEE);
        assert_eq!(after(always, &picks), []);
        assert_eq!(after(always, &[None; 5]), [], "splits");
    }

    #[test]
    fn no_rule_reaches_an_always_review_payee_so_nothing_else_is_proposed() {
        let rows = [
            rows(COFFEE, &[-300, -400, -500]),
            rows(GAS, &[-3000, -4000, -5000]),
        ]
        .concat();
        let evidence = Evidence {
            mode: ReviewMode::Always,
            corrections: &[GAS, GAS],
            rows: &rows,
            ..NOTHING
        };
        assert_eq!(proposed(&evidence), []);
    }

    #[test]
    fn a_clean_split_by_amount_proposes_the_smaller_side_then_the_rest() {
        let coffee = rows(COFFEE, &[-300, -850, -500]);
        let gas = rows(GAS, &[-3100, -4000, -5000]);
        let split = [
            (
                Trigger::AmountPattern,
                "[PayeeIs(9), AmountBetween(Money(-1999), Money(-1))]".to_owned(),
                COFFEE,
            ),
            whole_payee(Trigger::AmountPattern, GAS),
        ];
        // Whichever comes first, and ahead of a repeated correction.
        for rows in [
            [coffee.clone(), gas.clone()].concat(),
            [gas, coffee].concat(),
        ] {
            let evidence = Evidence {
                corrections: &[COFFEE, COFFEE],
                rows: &rows,
                ..NOTHING
            };
            assert_eq!(proposed(&evidence), split);
        }
        let money_in = [rows(FOOD, &[1, 2, 3]), rows(GAS, &[4, 5, 6])].concat();
        let evidence = Evidence {
            rows: &money_in,
            ..NOTHING
        };
        assert_eq!(
            proposed(&evidence)[0].1,
            "[PayeeIs(9), AmountBetween(Money(1), Money(3))]"
        );
    }

    #[test]
    fn a_split_that_isnt_clean_proposes_nothing() {
        let coffee = rows(COFFEE, &[-300, -400, -500]);
        let gas = rows(GAS, &[-3000, -4000, -5000]);
        let split_row = vec![(Money::from_minor(-9000), None)];
        for (case, parts) in [
            ("one category", vec![coffee.clone()]),
            ("too few on a side", vec![coffee.clone(), gas[..2].to_vec()]),
            (
                "overlapping",
                vec![coffee.clone(), gas.clone(), rows(COFFEE, &[-3500])],
            ),
            (
                "the same amount",
                vec![coffee.clone(), rows(GAS, &[-500, -600, -700])],
            ),
            (
                "a third category",
                vec![coffee.clone(), gas.clone(), rows(FOOD, &[-9000])],
            ),
            (
                "a refund",
                vec![coffee.clone(), gas.clone(), rows(GAS, &[3000])],
            ),
            (
                "a zero amount",
                vec![coffee.clone(), gas.clone(), rows(COFFEE, &[0])],
            ),
            (
                "a split row",
                vec![coffee.clone(), gas.clone(), split_row.clone()],
            ),
            ("a split row first", vec![split_row, coffee, gas]),
        ] {
            let rows = parts.concat();
            let evidence = Evidence {
                rows: &rows,
                ..NOTHING
            };
            assert_eq!(proposed(&evidence), [], "{case}");
        }
    }

    #[test]
    fn the_boundary_is_the_roundest_number_between_the_two_sides() {
        for (below, above, boundary) in [
            (850, 3100, 2000),
            (999, 1000, 1000),
            (1000, 1001, 1001),
            (1000, 1100, 1100),
            (450, 1210, 1000),
            (1210, 1290, 1250),
            (1, i64::MAX.unsigned_abs() + 1, 5_000_000_000_000_000_000),
        ] {
            assert_eq!(round_between(below, above), boundary, "{below} {above}");
        }
    }
}
