//! When the app proposes a rule (docs/spec/m3-categorization-review.md#rule-suggestions): the
//! four triggers that come from how a payee's transactions were categorized. The fifth, one of
//! Actual's own rules, is [`crate::actual_rules`].
//!
//! Pure: the caller loads what happened to the payee. A proposal is only that; a person makes
//! the rule.

use crate::Money;
use crate::history_vote::ReviewMode;
use crate::rules::{Condition, Direction, Facts};

/// How many corrections to one category make a rule worth proposing.
const CORRECTIONS: usize = 2;
/// How many picks in a row, all the same, do for an always-review payee.
pub const PICKS_IN_A_ROW: usize = 5;
/// How many rows each side of an amount split needs *(agent)*: with fewer, two categories often
/// fall apart by amount by chance.
const ROWS_A_SIDE: usize = 3;
/// How many kept rows in one category make a pattern *(agent)*: as many as corrections do.
const KEEPS: usize = 2;
/// Where an amount without an upper end stops, in minor units *(agent)*: a rule's amounts have two
/// ends, and this one is past any household's.
pub const NO_LIMIT: i64 = 100_000_000;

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
    /// Rows kept in the history re-check differ from the payee's others by one condition.
    RecheckKeep,
    /// One of Actual's rules, found by an import.
    ActualImport,
}

impl Trigger {
    /// As stored.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Trigger::RepeatedCorrection => "repeated_correction",
            Trigger::AmountPattern => "amount_pattern",
            Trigger::ConsistentReviewPick => "consistent_review_pick",
            Trigger::RecheckKeep => "recheck_keep",
            Trigger::ActualImport => "actual_import",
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
    /// Every categorized or split transaction.
    pub rows: &'a [Row],
}

/// A payee's transaction, as far as a rule could tell it from the others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub amount: Money,
    /// `None` for a split one.
    pub category: Option<i64>,
    /// A person kept it in the history re-check.
    pub kept: bool,
    pub account: i64,
    pub bank_category: Option<String>,
}

/// The rules to propose for a payee. An amount split gives two, the narrower first; the second is
/// its "otherwise", so it makes no sense without it. A clean split goes alone *(agent)*: one
/// category for the whole payee would undo it, and it covers what was kept. Otherwise kept rows give
/// one for each category they set apart, then repeated corrections one for each category, of which
/// only one is to be offered: the first the household hasn't dismissed.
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
    let kept = kept_apart(evidence.rows)
        .into_iter()
        .map(|(category, condition)| {
            let mut narrow = whole_payee(Trigger::RecheckKeep, category);
            narrow.conditions.push(condition);
            narrow
        });
    let repeated = repeated(evidence.corrections)
        .into_iter()
        .map(|category| whole_payee(Trigger::RepeatedCorrection, category));
    kept.chain(repeated).collect()
}

/// The categories rows were kept in, each with the condition that all its kept rows meet and none
/// of the payee's rows elsewhere does. Only a category that's the exception: with most of the
/// payee's rows in it, there's nothing to tell apart *(agent)*.
fn kept_apart(rows: &[Row]) -> Vec<(i64, Condition)> {
    let mut categories: Vec<i64> = rows
        .iter()
        .filter(|row| row.kept)
        .filter_map(|row| row.category)
        .collect();
    categories.sort_unstable();
    categories.dedup();
    categories
        .into_iter()
        .filter_map(|category| {
            let (own, others): (Vec<&Row>, Vec<&Row>) =
                rows.iter().partition(|row| row.category == Some(category));
            if own.len() >= others.len() {
                return None;
            }
            let kept: Vec<&Row> = own.into_iter().filter(|row| row.kept).collect();
            if kept.len() < KEEPS {
                return None;
            }
            Some((category, telling_apart(&kept, &others)?))
        })
        .collect()
}

/// The condition every one of `kept` meets and none of `others`: the way the money went, the
/// amounts, the account or the bank's category, the first that does *(agent)*.
fn telling_apart(kept: &[&Row], others: &[&Row]) -> Option<Condition> {
    let first = kept.first()?;
    let direction = Condition::AmountDirection(if first.amount.is_negative() {
        Direction::Out
    } else {
        Direction::In
    });
    let bank_category = first.bank_category.clone().map(Condition::BankCategoryIs);
    [
        Some(direction),
        kept_range(kept, others),
        Some(Condition::AccountIs(first.account)),
        bank_category,
    ]
    .into_iter()
    .flatten()
    .find(|condition| {
        let meets = |row: &&Row| {
            condition.matches(&Facts {
                payee: None,
                account: row.account,
                amount: row.amount,
                raw_description: "",
                bank_category: row.bank_category.as_deref(),
                may_transfer: false,
            })
        };
        kept.iter().all(meets) && !others.iter().any(meets)
    })
}

/// The amounts from `kept`'s smallest to its largest, widened to round numbers short of the
/// nearest of `others`, or all the way on a side where there's none. They may still hold one of
/// `others`, or not all of `kept` when it goes both ways.
fn kept_range(kept: &[&Row], others: &[&Row]) -> Option<Condition> {
    let out = kept.first()?.amount.is_negative();
    let sizes = |rows: &[&Row]| -> Vec<u64> {
        rows.iter()
            .filter(|row| row.amount.is_negative() == out && !row.amount.is_zero())
            .map(|row| row.amount.minor().unsigned_abs())
            .collect()
    };
    let (kept, others) = (sizes(kept), sizes(others));
    let (least, most) = (*kept.iter().min()?, *kept.iter().max()?);
    let below = others.iter().filter(|size| **size < least).max();
    let above = others.iter().filter(|size| **size > most).min();
    let from = below.map_or(1, |below| round_between(*below, least));
    let to = above.map_or(NO_LIMIT.unsigned_abs(), |above| {
        round_between(most, *above) - 1
    });
    sized(out, from, to)
}

/// Amounts of these sizes, both included, in the direction the money went.
fn sized(out: bool, from: u64, to: u64) -> Option<Condition> {
    let (from, to) = (i64::try_from(from).ok()?, i64::try_from(to).ok()?);
    let (low, high) = if out { (-to, -from) } else { (from, to) };
    Some(Condition::AmountBetween(
        Money::from_minor(low),
        Money::from_minor(high),
    ))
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
fn amount_split(rows: &[Row]) -> Option<AmountSplit> {
    let first = rows.first()?;
    let out = first.amount.is_negative();
    let first = first.category?;
    let mut one = Vec::new();
    let mut other = Vec::new();
    let mut second = None;
    for Row {
        amount, category, ..
    } in rows
    {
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
    let range = sized(out, 1, round_between(below, above) - 1)?;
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

    fn rows(category: i64, amounts: &[i64]) -> Vec<Row> {
        amounts
            .iter()
            .map(|minor| Row {
                amount: Money::from_minor(*minor),
                category: Some(category),
                kept: false,
                account: 1,
                bank_category: None,
            })
            .collect()
    }

    /// As [`rows`], each kept in the history re-check.
    fn kept(category: i64, amounts: &[i64]) -> Vec<Row> {
        let kept = |row| Row { kept: true, ..row };
        rows(category, amounts).into_iter().map(kept).collect()
    }

    /// What's proposed for these rows alone, without the payee.
    fn from_rows(parts: &[Vec<Row>]) -> Vec<(Trigger, String, i64)> {
        let evidence = Evidence {
            rows: &parts.concat(),
            ..NOTHING
        };
        proposed(&evidence)
            .into_iter()
            .map(|(trigger, conditions, category)| {
                let rest = conditions.strip_prefix("[PayeeIs(9), ").unwrap_or("whole]");
                let rest = rest.strip_suffix(']').unwrap().to_owned();
                (trigger, rest, category)
            })
            .collect()
    }

    fn keep(condition: &str, category: i64) -> (Trigger, String, i64) {
        (Trigger::RecheckKeep, condition.to_owned(), category)
    }

    #[test]
    fn triggers_are_stored_by_name() {
        let names = [
            Trigger::RepeatedCorrection,
            Trigger::AmountPattern,
            Trigger::ConsistentReviewPick,
            Trigger::RecheckKeep,
            Trigger::ActualImport,
        ]
        .map(Trigger::as_str);
        assert_eq!(
            names,
            [
                "repeated_correction",
                "amount_pattern",
                "consistent_review_pick",
                "recheck_keep",
                "actual_import"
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
        let split_row = vec![Row {
            category: None,
            ..rows(COFFEE, &[-9000]).remove(0)
        }];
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
    fn keeps_that_an_amount_sets_apart_propose_it() {
        let gas = rows(GAS, &[-3000, -4000, -5000, -6000]);
        for (case, keeps, amounts) in [
            ("smaller", [-300, -450], "Money(-1999), Money(-1)"),
            ("larger", [-9000, -9500], "Money(-100000000), Money(-8000)"),
            ("between", [-4200, -4600], "Money(-4999), Money(-4100)"),
        ] {
            assert_eq!(
                from_rows(&[gas.clone(), kept(COFFEE, &keeps)]),
                [keep(&format!("AmountBetween({amounts})"), COFFEE)],
                "{case}"
            );
        }
        // Ones not kept yet don't count either way; each category kept has its own.
        let waiting = rows(COFFEE, &[-4500]);
        let food = kept(FOOD, &[-9000, -9500]);
        assert_eq!(
            from_rows(&[gas, kept(COFFEE, &[-300, -450]), waiting, food]),
            [
                keep("AmountBetween(Money(-1999), Money(-1))", COFFEE),
                keep("AmountBetween(Money(-100000000), Money(-8000))", FOOD)
            ]
        );
    }

    #[test]
    fn keeps_can_be_set_apart_by_direction_account_or_bank_category() {
        let gas = rows(GAS, &[-300, -400, -500, -600]);
        let refunds = kept(COFFEE, &[350, 450]);
        assert_eq!(
            from_rows(&[gas.clone(), refunds]),
            [keep("AmountDirection(In)", COFFEE)]
        );
        let paid = [gas.clone(), rows(GAS, &[900])].concat();
        let on_the_other = |row| Row { account: 2, ..row };
        let elsewhere: Vec<Row> = kept(COFFEE, &[-350, -550])
            .into_iter()
            .map(on_the_other)
            .collect();
        assert_eq!(
            from_rows(&[paid.clone(), elsewhere]),
            [keep("AccountIs(2)", COFFEE)]
        );
        let labelled: Vec<Row> = kept(COFFEE, &[-350, 550])
            .into_iter()
            .zip(["Snacks", "SNACKS"])
            .map(|(row, label)| Row {
                bank_category: Some(label.to_owned()),
                ..row
            })
            .collect();
        assert_eq!(
            from_rows(&[paid, labelled]),
            [keep("BankCategoryIs(\"Snacks\")", COFFEE)]
        );
    }

    #[test]
    fn keeps_that_nothing_sets_apart_propose_nothing() {
        let gas = rows(GAS, &[-3000, -4000, -5000, -6000]);
        let split_row = Row {
            category: None,
            ..rows(COFFEE, &[-350]).remove(0)
        };
        for (case, parts) in [
            ("only one", vec![gas.clone(), kept(COFFEE, &[-300])]),
            (
                "among the others",
                vec![gas.clone(), kept(COFFEE, &[-300, -4500])],
            ),
            (
                "the same amount",
                vec![gas.clone(), kept(COFFEE, &[-300, -3000])],
            ),
            (
                "a split row in between",
                vec![gas.clone(), kept(COFFEE, &[-300, -400]), vec![split_row]],
            ),
            (
                "most of them",
                vec![rows(GAS, &[-3000, -4000]), kept(COFFEE, &[-300, -400])],
            ),
            ("not kept", vec![gas, rows(COFFEE, &[-300, -400])]),
        ] {
            assert_eq!(from_rows(&parts), [], "{case}");
        }
    }

    #[test]
    fn a_clean_split_by_amount_covers_the_keeps_and_corrections_come_after_them() {
        let gas = rows(GAS, &[-3000, -4000, -5000, -6000]);
        let coffee = kept(COFFEE, &[-300, -400, -500]);
        let triggers = |rows: &[Row]| -> Vec<(Trigger, i64)> {
            let evidence = Evidence {
                corrections: &[GAS, GAS],
                rows,
                ..NOTHING
            };
            let found = propose(&evidence).into_iter();
            found.map(|p| (p.trigger, p.category)).collect()
        };
        assert_eq!(
            triggers(&[gas.clone(), coffee.clone()].concat()),
            [
                (Trigger::AmountPattern, COFFEE),
                (Trigger::AmountPattern, GAS)
            ]
        );
        assert_eq!(
            triggers(&[gas, coffee[..2].to_vec()].concat()),
            [
                (Trigger::RecheckKeep, COFFEE),
                (Trigger::RepeatedCorrection, GAS)
            ]
        );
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
