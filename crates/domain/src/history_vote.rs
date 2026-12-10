//! The payee history vote, step 5 of the categorization pipeline
//! (docs/spec/m3-categorization-review.md#5-payee-history-vote), with the payee review
//! setting of step 3 folded in: from a payee's past rows, auto-apply its usual category or send
//! the new row to Review with the history pick first and the reason.
//!
//! Pure: the caller reads the payee's whole history (no window) from the current rows, so a
//! fix in Review changes the next vote.

use std::fmt;
use std::str::FromStr;

/// How a payee's new rows are categorized (`payees.review_mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ReviewMode {
    /// The normal cascade.
    #[default]
    Auto,
    /// Never auto-categorized; always to Review, with suggestions.
    Always,
    /// The top history pick applies even when history is mixed; only a first sighting with no
    /// history goes to Review.
    Never,
}

impl ReviewMode {
    /// As stored.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ReviewMode::Auto => "auto",
            ReviewMode::Always => "always",
            ReviewMode::Never => "never",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} isn't a review mode")]
pub struct UnknownReviewMode(pub String);

impl FromStr for ReviewMode {
    type Err = UnknownReviewMode;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "auto" => Ok(ReviewMode::Auto),
            "always" => Ok(ReviewMode::Always),
            "never" => Ok(ReviewMode::Never),
            _ => Err(UnknownReviewMode(text.to_owned())),
        }
    }
}

/// One of the payee's earlier rows, oldest first. `C` names a category (its id).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Past<C> {
    /// A row with one category. `by_user`: a person set it (`categorized_by = 'user'`).
    Categorized { category: C, by_user: bool },
    /// A split row: one "mixed" vote; its lines don't vote.
    Split,
    /// Not categorized yet (waiting in Review, say): no vote.
    Uncategorized,
}

/// The votes for one category.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Count<C> {
    pub category: C,
    pub votes: usize,
    /// How many of the votes a person cast; breaks ties *(agent)*.
    by_user: usize,
    /// Where the latest vote sits in the history; breaks remaining ties, newest first *(agent)*.
    last_seen: usize,
}

/// A payee's votes: categories most votes first, then the split rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tally<C> {
    /// Most votes first; a tie goes to more votes set by a person, then to the newer.
    pub ranked: Vec<Count<C>>,
    /// Split rows, each one "mixed" vote.
    pub splits: usize,
}

impl<C: PartialEq + Clone> Tally<C> {
    /// Counts the votes in `history` (oldest first).
    #[must_use]
    pub fn of(history: &[Past<C>]) -> Self {
        let mut ranked: Vec<Count<C>> = Vec::new();
        let mut splits = 0;
        for (at, row) in history.iter().enumerate() {
            match row {
                Past::Categorized { category, by_user } => {
                    let by_user = usize::from(*by_user);
                    if let Some(count) = ranked.iter_mut().find(|c| c.category == *category) {
                        count.votes += 1;
                        count.by_user += by_user;
                        count.last_seen = at;
                    } else {
                        ranked.push(Count {
                            category: category.clone(),
                            votes: 1,
                            by_user,
                            last_seen: at,
                        });
                    }
                }
                Past::Split => splits += 1,
                Past::Uncategorized => {}
            }
        }
        ranked.sort_by(|a, b| {
            (b.votes, b.by_user, b.last_seen).cmp(&(a.votes, a.by_user, a.last_seen))
        });
        Tally { ranked, splits }
    }
}

impl<C> Tally<C> {
    /// Every vote: categorized rows and split rows.
    #[must_use]
    pub fn votes(&self) -> usize {
        self.ranked.iter().map(|c| c.votes).sum::<usize>() + self.splits
    }

    /// The categories, history pick first: Review's suggestions.
    pub fn picks(&self) -> impl Iterator<Item = &C> {
        self.ranked.iter().map(|c| &c.category)
    }
}

/// The share of the votes the top category needs to auto-apply: 9 in 10.
const AUTO_APPLY: (usize, usize) = (9, 10);
/// The share of split rows that sends a payee to Review as often split: 1 in 4.
const OFTEN_SPLIT: (usize, usize) = (1, 4);
/// The often-split rule counts from the payee's 4th appearance: 3 earlier votes *(agent)*.
const OFTEN_SPLIT_FROM: usize = 3;
/// A mixed-history reason names at most this many categories *(agent)*.
const REASON_CATEGORIES: usize = 3;

/// Whether `part` is at least `share` of `whole`.
fn at_least(part: usize, whole: usize, (num, den): (usize, usize)) -> bool {
    part * den >= whole * num
}

/// Why a row goes to Review.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// A first sighting: no earlier vote.
    NewPayee,
    /// The payee is set to always review.
    AlwaysReview,
    /// No category holds 90% of the votes.
    MixedHistory,
    /// Split about 1 in 4 times or more.
    OftenSplit,
}

/// What the vote decided for a payee's new row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision<C> {
    /// Auto-apply `category` (`categorized_by = 'history'`): it holds `votes` of `of`.
    Apply {
        category: C,
        votes: usize,
        of: usize,
    },
    /// To Review, with the tally's picks as suggestions, history pick first.
    Review { why: Why, tally: Tally<C> },
}

impl<C> Decision<C> {
    /// The categories to offer, history pick first: the applied one, or Review's picks.
    #[must_use]
    pub fn suggestions(&self) -> Vec<&C> {
        match self {
            Decision::Apply { category, .. } => vec![category],
            Decision::Review { tally, .. } => tally.picks().collect(),
        }
    }

    /// The reason shown with the row, naming categories with `name`: "9 of 10 → Groceries",
    /// "mixed history: 6 Groceries, 3 Household".
    pub fn reason<N: fmt::Display>(&self, name: impl Fn(&C) -> N) -> String {
        match self {
            Decision::Apply {
                category,
                votes,
                of,
            } => {
                format!("{votes} of {of} → {}", name(category))
            }
            Decision::Review { why, tally } => match why {
                Why::NewPayee => "new payee".to_owned(),
                Why::AlwaysReview => "always-review payee".to_owned(),
                Why::OftenSplit => format!("often split: {} of {}", tally.splits, tally.votes()),
                Why::MixedHistory => {
                    let mut parts: Vec<String> = tally
                        .ranked
                        .iter()
                        .take(REASON_CATEGORIES)
                        .map(|c| format!("{} {}", c.votes, name(&c.category)))
                        .collect();
                    if tally.splits > 0 {
                        parts.push(format!("{} split", tally.splits));
                    }
                    format!("mixed history: {}", parts.join(", "))
                }
            },
        }
    }
}

/// Decides a payee's new row from its review `mode` and its earlier rows (oldest first).
#[must_use]
pub fn decide<C: PartialEq + Clone>(mode: ReviewMode, history: &[Past<C>]) -> Decision<C> {
    let tally = Tally::of(history);
    let review = |why| Decision::Review {
        why,
        tally: tally.clone(),
    };
    if mode == ReviewMode::Always {
        return review(Why::AlwaysReview);
    }
    let of = tally.votes();
    let Some(top) = tally.ranked.first() else {
        // Nothing to apply: a first sighting, or only split rows *(agent)*.
        return review(if of == 0 {
            Why::NewPayee
        } else {
            Why::MixedHistory
        });
    };
    let apply = Decision::Apply {
        category: top.category.clone(),
        votes: top.votes,
        of,
    };
    if mode == ReviewMode::Never || at_least(top.votes, of, AUTO_APPLY) {
        apply
    } else if of >= OFTEN_SPLIT_FROM && at_least(tally.splits, of, OFTEN_SPLIT) {
        review(Why::OftenSplit)
    } else {
        review(Why::MixedHistory)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROCERIES: u8 = 1;
    const HOUSEHOLD: u8 = 2;
    const DINING: u8 = 3;
    const GAS: u8 = 4;

    fn name(category: u8) -> &'static str {
        ["", "Groceries", "Household", "Dining", "Gas"][usize::from(category)]
    }

    fn cat(category: u8) -> Past<u8> {
        Past::Categorized {
            category,
            by_user: false,
        }
    }

    fn user(category: u8) -> Past<u8> {
        Past::Categorized {
            category,
            by_user: true,
        }
    }

    /// `n` rows of `row`.
    fn times(n: usize, row: &Past<u8>) -> Vec<Past<u8>> {
        vec![row.clone(); n]
    }

    fn history(parts: &[(usize, Past<u8>)]) -> Vec<Past<u8>> {
        parts.iter().flat_map(|(n, row)| times(*n, row)).collect()
    }

    type Case = (&'static str, ReviewMode, Vec<Past<u8>>, &'static str);

    fn check(cases: &[Case]) {
        for (case, mode, past, reason) in cases {
            assert_eq!(decide(*mode, past).reason(|c| name(*c)), *reason, "{case}");
        }
    }

    #[test]
    fn auto_applies_from_the_2nd_appearance_at_90_percent() {
        use ReviewMode::Auto;
        let split = Past::Split;
        let none = Past::Uncategorized;
        check(&[
            // 1st / 2nd appearance.
            ("first sighting", Auto, vec![], "new payee"),
            (
                "2nd appearance",
                Auto,
                history(&[(1, cat(GROCERIES))]),
                "1 of 1 → Groceries",
            ),
            (
                "uncategorized rows don't vote",
                Auto,
                history(&[(2, none.clone())]),
                "new payee",
            ),
            (
                "uncategorized rows aren't in the share",
                Auto,
                history(&[(1, none.clone()), (1, cat(GROCERIES))]),
                "1 of 1 → Groceries",
            ),
            // The 90% edge.
            (
                "90% applies",
                Auto,
                history(&[(9, cat(GROCERIES)), (1, cat(HOUSEHOLD))]),
                "9 of 10 → Groceries",
            ),
            (
                "89% is mixed",
                Auto,
                history(&[(8, cat(GROCERIES)), (1, cat(HOUSEHOLD))]),
                "mixed history: 8 Groceries, 1 Household",
            ),
            (
                "89.5% is mixed",
                Auto,
                history(&[(17, cat(GROCERIES)), (2, cat(HOUSEHOLD))]),
                "mixed history: 17 Groceries, 2 Household",
            ),
            (
                "a mixed reason names three categories and the splits",
                Auto,
                history(&[
                    (6, cat(GROCERIES)),
                    (3, cat(HOUSEHOLD)),
                    (2, cat(DINING)),
                    (1, cat(GAS)),
                    (1, split.clone()),
                ]),
                "mixed history: 6 Groceries, 3 Household, 2 Dining, 1 split",
            ),
            // Splits: one mixed vote each.
            (
                "a split row is a mixed vote",
                Auto,
                history(&[(9, cat(GROCERIES)), (1, split.clone())]),
                "9 of 10 → Groceries",
            ),
            (
                "a split row can tip the share below 90%",
                Auto,
                history(&[(8, cat(GROCERIES)), (1, split.clone())]),
                "mixed history: 8 Groceries, 1 split",
            ),
            (
                "only split rows: nothing to apply",
                Auto,
                history(&[(1, split.clone())]),
                "mixed history: 1 split",
            ),
            // The 1-in-4 split edge, from the 4th appearance.
            (
                "1 in 4 split",
                Auto,
                history(&[(3, cat(GROCERIES)), (1, split.clone())]),
                "often split: 1 of 4",
            ),
            (
                "1 in 3 split at the 4th appearance",
                Auto,
                history(&[(2, cat(GROCERIES)), (1, split.clone())]),
                "often split: 1 of 3",
            ),
            (
                "1 in 2 split at the 3rd appearance is only mixed",
                Auto,
                history(&[(1, cat(GROCERIES)), (1, split.clone())]),
                "mixed history: 1 Groceries, 1 split",
            ),
            (
                "1 in 5 split isn't often",
                Auto,
                history(&[(4, cat(GROCERIES)), (1, split.clone())]),
                "mixed history: 4 Groceries, 1 split",
            ),
        ]);
    }

    #[test]
    fn the_review_setting_overrides_the_vote() {
        use ReviewMode::{Always, Never};
        let split = Past::Split;
        check(&[
            // Never review.
            (
                "never review applies a mixed pick",
                Never,
                history(&[(2, cat(GROCERIES)), (1, cat(HOUSEHOLD)), (2, split.clone())]),
                "2 of 5 → Groceries",
            ),
            (
                "never review: a first sighting still reviews",
                Never,
                vec![],
                "new payee",
            ),
            (
                "never review: only split rows still review",
                Never,
                history(&[(2, split.clone())]),
                "mixed history: 2 split",
            ),
            // Always review.
            (
                "always review never applies",
                Always,
                history(&[(10, cat(GROCERIES))]),
                "always-review payee",
            ),
            (
                "always review: a first sighting",
                Always,
                vec![],
                "always-review payee",
            ),
        ]);
    }

    #[test]
    fn review_suggests_the_history_pick_first() {
        let past = history(&[(1, cat(HOUSEHOLD)), (3, cat(GROCERIES)), (1, Past::Split)]);
        for mode in [ReviewMode::Auto, ReviewMode::Always] {
            assert_eq!(decide(mode, &past).suggestions(), [&GROCERIES, &HOUSEHOLD]);
        }
    }

    #[test]
    fn applying_names_the_category_and_its_share() {
        let past = history(&[(9, cat(GROCERIES)), (1, cat(HOUSEHOLD))]);
        assert_eq!(
            decide(ReviewMode::Auto, &past),
            Decision::Apply {
                category: GROCERIES,
                votes: 9,
                of: 10
            }
        );
        assert_eq!(decide(ReviewMode::Auto, &past).suggestions(), [&GROCERIES]);
    }

    #[test]
    fn a_tie_goes_to_the_user_then_to_the_newer() {
        let top = |past: &[Past<u8>]| Tally::of(past).picks().next().copied();
        assert_eq!(top(&[user(GROCERIES), cat(HOUSEHOLD)]), Some(GROCERIES));
        assert_eq!(top(&[cat(HOUSEHOLD), user(GROCERIES)]), Some(GROCERIES));
        assert_eq!(top(&[cat(HOUSEHOLD), cat(GROCERIES)]), Some(GROCERIES));
        assert_eq!(top(&[cat(GROCERIES), cat(HOUSEHOLD)]), Some(HOUSEHOLD));
        // More votes still win over a person's.
        assert_eq!(
            top(&[user(GROCERIES), cat(HOUSEHOLD), cat(HOUSEHOLD)]),
            Some(HOUSEHOLD)
        );
    }

    #[test]
    fn review_mode_round_trips_as_stored() {
        for mode in [ReviewMode::Auto, ReviewMode::Always, ReviewMode::Never] {
            assert_eq!(mode.as_str().parse(), Ok(mode));
        }
        assert_eq!(ReviewMode::default(), ReviewMode::Auto);
        assert_eq!(
            "sometimes".parse::<ReviewMode>(),
            Err(UnknownReviewMode("sometimes".to_owned()))
        );
    }
}
