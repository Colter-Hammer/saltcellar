//! Rules, step 4 of the categorization pipeline
//! (docs/spec/m3-categorization-review.md#4-rules): conditions that must all match, the
//! actions they lead to, and the order rules are tried in.
//!
//! Pure: the caller loads the enabled rules and describes the transaction. Ids are the
//! database's.

use std::cmp::Reverse;

use regex::{Regex, RegexBuilder};

use crate::Money;

/// The longest regex a rule may hold, in characters *(agent)*.
const PATTERN_MAX_CHARS: usize = 200;
/// The most memory a compiled regex may take, so that `a{1000}{1000}` is refused *(agent)*.
/// Ordinary Unicode classes need room: `\w{4,20}` alone takes more than 256 KiB.
const PATTERN_MAX_BYTES: usize = 1024 * 1024;
/// The longest text a contains or bank category condition may hold, in characters *(agent)*.
const TEXT_MAX_CHARS: usize = 200;
/// The most conditions, and the most actions, a rule may have *(agent)*.
const PARTS_MAX: usize = 20;

/// A case-insensitive regex that's safe to run: the engine doesn't backtrack, so a search
/// takes time linear in the text, and the pattern's length and compiled size are capped.
#[derive(Debug, Clone)]
pub struct Pattern(Regex);

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PatternError {
    /// It would match every row.
    #[error("a pattern can't be empty")]
    Empty,
    #[error("a pattern can be at most {PATTERN_MAX_CHARS} characters")]
    TooLong,
    /// Bad syntax, something the engine can't do (backreferences, look-around), or a
    /// pattern that compiles too large.
    #[error("not a usable pattern: {0}")]
    Invalid(#[from] regex::Error),
}

impl Pattern {
    /// Compiles `pattern`.
    ///
    /// # Errors
    /// [`PatternError`] if it's empty, too long or the engine refuses it.
    pub fn new(pattern: &str) -> Result<Self, PatternError> {
        if pattern.is_empty() {
            return Err(PatternError::Empty);
        }
        if pattern.chars().count() > PATTERN_MAX_CHARS {
            return Err(PatternError::TooLong);
        }
        let regex = RegexBuilder::new(pattern)
            .case_insensitive(true)
            .size_limit(PATTERN_MAX_BYTES)
            .build()?;
        Ok(Pattern(regex))
    }

    /// As written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

/// Which way money went: in is a positive amount, out a negative one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    In,
    Out,
}

/// One thing a transaction must be. Amounts are signed, as stored; text ignores case.
#[derive(Debug, Clone)]
pub enum Condition {
    PayeeIs(i64),
    DescriptionContains(String),
    DescriptionMatches(Pattern),
    AmountIs(Money),
    /// Both ends included, in either order.
    AmountBetween(Money, Money),
    AmountDirection(Direction),
    AccountIs(i64),
    BankCategoryIs(String),
    BankCategoryContains(String),
}

/// How narrow a condition is, for ordering rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Narrowness {
    Exact,
    Range,
    Contains,
}

impl Condition {
    #[must_use]
    pub fn matches(&self, row: &Facts<'_>) -> bool {
        match self {
            Condition::PayeeIs(payee) => row.payee == Some(*payee),
            Condition::DescriptionContains(part) => contains(row.raw_description, part),
            Condition::DescriptionMatches(pattern) => pattern.0.is_match(row.raw_description),
            Condition::AmountIs(amount) => row.amount == *amount,
            Condition::AmountBetween(a, b) => (*a.min(b)..=*a.max(b)).contains(&row.amount),
            Condition::AmountDirection(Direction::In) => row.amount > Money::ZERO,
            Condition::AmountDirection(Direction::Out) => row.amount.is_negative(),
            Condition::AccountIs(account) => row.account == *account,
            Condition::BankCategoryIs(label) => row
                .bank_category
                .is_some_and(|own| own.to_lowercase() == label.to_lowercase()),
            Condition::BankCategoryContains(part) => {
                row.bank_category.is_some_and(|own| contains(own, part))
            }
        }
    }

    fn narrowness(&self) -> Narrowness {
        match self {
            Condition::PayeeIs(_)
            | Condition::AmountIs(_)
            | Condition::AccountIs(_)
            | Condition::BankCategoryIs(_) => Narrowness::Exact,
            Condition::AmountBetween(..) | Condition::AmountDirection(_) => Narrowness::Range,
            Condition::DescriptionContains(_)
            | Condition::DescriptionMatches(_)
            | Condition::BankCategoryContains(_) => Narrowness::Contains,
        }
    }
}

/// Whether `part` is in `text`, ignoring case. An empty `part` is in nothing.
fn contains(text: &str, part: &str) -> bool {
    !part.is_empty() && text.to_lowercase().contains(&part.to_lowercase())
}

/// What a matched rule does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    SetCategory(i64),
    RenamePayee(i64),
    SendToReview,
    AddTag(i64),
    /// Mark as a transfer to this account.
    MarkTransferTo(i64),
}

/// Why a rule can't be saved as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ConditionsError {
    #[error("Add a condition.")]
    None,
    #[error("Use at most {PARTS_MAX} conditions.")]
    TooMany,
    #[error("Enter the text to look for.")]
    BlankText,
    #[error("Use at most {TEXT_MAX_CHARS} characters of text.")]
    LongText,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ActionsError {
    #[error("Add an action.")]
    None,
    #[error("Use at most {PARTS_MAX} actions.")]
    TooMany,
    /// More than one of set category, send to Review and mark as transfer: a transaction ends up
    /// in one place.
    #[error("Choose one of a category, Review and a transfer.")]
    SeveralOutcomes,
    #[error("Choose one payee.")]
    SeveralPayees,
}

/// Whether a rule can have these conditions *(agent)*.
///
/// # Errors
/// [`ConditionsError`] if there are none or too many, or one's text is blank or too long.
pub fn check_conditions(conditions: &[Condition]) -> Result<(), ConditionsError> {
    if conditions.is_empty() {
        return Err(ConditionsError::None);
    }
    if conditions.len() > PARTS_MAX {
        return Err(ConditionsError::TooMany);
    }
    for condition in conditions {
        if let Condition::DescriptionContains(text)
        | Condition::BankCategoryIs(text)
        | Condition::BankCategoryContains(text) = condition
        {
            if text.trim().is_empty() {
                return Err(ConditionsError::BlankText);
            }
            if text.chars().count() > TEXT_MAX_CHARS {
                return Err(ConditionsError::LongText);
            }
        }
    }
    Ok(())
}

/// Whether a rule can take these actions together *(agent)*.
///
/// # Errors
/// [`ActionsError`] if there are none or too many, or two contradict each other.
pub fn check_actions(actions: &[Action]) -> Result<(), ActionsError> {
    if actions.is_empty() {
        return Err(ActionsError::None);
    }
    if actions.len() > PARTS_MAX {
        return Err(ActionsError::TooMany);
    }
    let count = |wanted: fn(&Action) -> bool| actions.iter().filter(|a| wanted(a)).count();
    let outcomes = count(|action| {
        matches!(
            action,
            Action::SetCategory(_) | Action::SendToReview | Action::MarkTransferTo(_)
        )
    });
    if outcomes > 1 {
        return Err(ActionsError::SeveralOutcomes);
    }
    if count(|action| matches!(action, Action::RenamePayee(_))) > 1 {
        return Err(ActionsError::SeveralPayees);
    }
    Ok(())
}

/// A user-approved rule.
#[derive(Debug, Clone)]
pub struct Rule {
    pub id: i64,
    pub name: String,
    /// Breaks ties between equally specific rules; the lower number goes first *(agent)*.
    pub priority: i64,
    /// All must match.
    pub conditions: Vec<Condition>,
    pub actions: Vec<Action>,
}

/// What rules can look at on a transaction.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    pub payee: Option<i64>,
    pub account: i64,
    pub amount: Money,
    /// The bank's description, as sent.
    pub raw_description: &'a str,
    pub bank_category: Option<&'a str>,
    /// Whether a rule may make it a transfer: not once a person said it isn't one.
    pub may_transfer: bool,
}

impl Rule {
    /// Whether every condition matches. A rule without conditions matches nothing, so it
    /// can't swallow every row *(agent)*.
    #[must_use]
    pub fn matches(&self, row: &Facts<'_>) -> bool {
        !self.conditions.is_empty() && self.conditions.iter().all(|c| c.matches(row))
    }

    /// Whether its actions can be taken on `row`: a transfer is with another account, moves some
    /// money, and isn't one a person said no to *(agent)*.
    fn can_act(&self, row: &Facts<'_>) -> bool {
        self.actions.iter().all(|action| match action {
            Action::MarkTransferTo(account) => {
                row.may_transfer && *account != row.account && !row.amount.is_zero()
            }
            _ => true,
        })
    }

    /// Sorts the rule that should be tried first lowest: more conditions, then more exact
    /// ones, then more ranges, then the lower priority number, then the older rule
    /// *(agent)*.
    fn rank(&self) -> (Reverse<usize>, Reverse<usize>, Reverse<usize>, i64, i64) {
        let count = |wanted| {
            let of_kind = self.conditions.iter().filter(|c| c.narrowness() == wanted);
            Reverse(of_kind.count())
        };
        (
            Reverse(self.conditions.len()),
            count(Narrowness::Exact),
            count(Narrowness::Range),
            self.priority,
            self.id,
        )
    }
}

/// Rules in the order they're tried: most specific first.
#[derive(Debug, Clone, Default)]
pub struct RuleSet(Vec<Rule>);

impl RuleSet {
    #[must_use]
    pub fn new(mut rules: Vec<Rule>) -> Self {
        rules.sort_by_cached_key(Rule::rank);
        RuleSet(rules)
    }

    /// The rules, in the order they're tried.
    #[must_use]
    pub fn rules(&self) -> &[Rule] {
        &self.0
    }

    /// The rule that applies to `row`: the first that matches and whose actions can be taken on
    /// it. Rules don't stack *(agent)*.
    #[must_use]
    pub fn first_match(&self, row: &Facts<'_>) -> Option<&Rule> {
        self.0
            .iter()
            .find(|rule| rule.matches(row) && rule.can_act(row))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COFFEE: i64 = 7;
    const CHECKING: i64 = 1;

    fn row() -> Facts<'static> {
        Facts {
            payee: Some(COFFEE),
            account: CHECKING,
            amount: money(-450),
            raw_description: "SQ *DEMO COFFEE 0042",
            bank_category: Some("Food & Drink"),
            may_transfer: true,
        }
    }

    fn money(minor: i64) -> Money {
        Money::from_minor(minor)
    }

    fn regex(pattern: &str) -> Condition {
        Condition::DescriptionMatches(Pattern::new(pattern).unwrap())
    }

    fn holds(condition: &Condition) -> bool {
        condition.matches(&row())
    }

    fn rule(id: i64, priority: i64, conditions: Vec<Condition>) -> Rule {
        Rule {
            id,
            name: format!("rule {id}"),
            priority,
            conditions,
            actions: vec![Action::SetCategory(id)],
        }
    }

    #[test]
    fn a_transfer_rule_that_cant_act_is_passed_over() {
        let transfer = |account| Rule {
            actions: vec![Action::MarkTransferTo(account)],
            ..rule(1, 0, vec![Condition::DescriptionContains("demo".into())])
        };
        let next = rule(2, 0, vec![Condition::DescriptionContains("sq".into())]);
        let applies = |account, row: &Facts<'_>| {
            let rules = RuleSet::new(vec![transfer(account), next.clone()]);
            rules.first_match(row).map(|rule| rule.id)
        };
        assert_eq!(applies(CHECKING + 1, &row()), Some(1));
        assert_eq!(applies(CHECKING, &row()), Some(2), "its own account");
        let zero = Facts {
            amount: Money::ZERO,
            ..row()
        };
        assert_eq!(applies(CHECKING + 1, &zero), Some(2));
        let refused = Facts {
            may_transfer: false,
            ..row()
        };
        assert_eq!(applies(CHECKING + 1, &refused), Some(2));
    }

    #[test]
    fn conditions_need_something_to_look_for() {
        assert_eq!(check_conditions(&[]), Err(ConditionsError::None));
        let long = "x".repeat(TEXT_MAX_CHARS + 1);
        for make in [
            Condition::DescriptionContains,
            Condition::BankCategoryIs,
            Condition::BankCategoryContains,
        ] {
            let check = |text: &str| check_conditions(&[make(text.to_owned())]);
            assert_eq!(check("gas"), Ok(()));
            assert_eq!(check(" "), Err(ConditionsError::BlankText));
            assert_eq!(check(&long), Err(ConditionsError::LongText));
        }
        let many = vec![Condition::PayeeIs(1); PARTS_MAX + 1];
        assert_eq!(check_conditions(&many), Err(ConditionsError::TooMany));
        assert_eq!(check_conditions(&many[1..]), Ok(()));
    }

    #[test]
    fn actions_cant_contradict_each_other() {
        use Action::{AddTag, MarkTransferTo, RenamePayee, SendToReview, SetCategory};
        assert_eq!(check_actions(&[]), Err(ActionsError::None));
        assert_eq!(
            check_actions(&[SetCategory(1), RenamePayee(1), AddTag(1), AddTag(2)]),
            Ok(())
        );
        for pair in [
            [SetCategory(1), SendToReview],
            [SetCategory(1), SetCategory(2)],
            [MarkTransferTo(1), SetCategory(2)],
            [SendToReview, MarkTransferTo(1)],
        ] {
            assert_eq!(check_actions(&pair), Err(ActionsError::SeveralOutcomes));
        }
        assert_eq!(
            check_actions(&[RenamePayee(1), RenamePayee(2)]),
            Err(ActionsError::SeveralPayees)
        );
        assert_eq!(
            check_actions(&[AddTag(1); PARTS_MAX + 1]),
            Err(ActionsError::TooMany)
        );
    }

    fn order(rules: Vec<Rule>) -> Vec<i64> {
        RuleSet::new(rules).rules().iter().map(|r| r.id).collect()
    }

    #[test]
    fn payee_is() {
        assert!(holds(&Condition::PayeeIs(COFFEE)));
        assert!(!holds(&Condition::PayeeIs(8)));
        let unknown = Facts {
            payee: None,
            ..row()
        };
        assert!(!Condition::PayeeIs(COFFEE).matches(&unknown));
    }

    #[test]
    fn description_contains_ignores_case() {
        let has = |part: &str| holds(&Condition::DescriptionContains(part.to_owned()));
        assert!(has("demo Coffee"));
        assert!(!has("bakery"));
        assert!(!has(""));
    }

    #[test]
    fn description_matches_a_regex_ignoring_case() {
        assert!(holds(&regex(r"demo\s+coffee \d+$")));
        assert!(!holds(&regex("^coffee")));
    }

    #[test]
    fn amount_is_signed() {
        assert!(holds(&Condition::AmountIs(money(-450))));
        assert!(!holds(&Condition::AmountIs(money(450))));
    }

    #[test]
    fn amount_between_includes_both_ends_in_either_order() {
        let between = |a, b| holds(&Condition::AmountBetween(money(a), money(b)));
        assert!(between(-1000, -450));
        assert!(between(-450, -100));
        assert!(between(-100, -1000));
        assert!(!between(-449, 0));
        assert!(!between(-1000, -451));
    }

    #[test]
    fn amount_direction() {
        let is = |direction, amount| {
            let row = Facts {
                amount: money(amount),
                ..row()
            };
            Condition::AmountDirection(direction).matches(&row)
        };
        assert!(is(Direction::Out, -1));
        assert!(!is(Direction::Out, 1));
        assert!(is(Direction::In, 1));
        assert!(!is(Direction::In, -1));
        assert!(!is(Direction::In, 0) && !is(Direction::Out, 0));
    }

    #[test]
    fn account_is() {
        assert!(holds(&Condition::AccountIs(CHECKING)));
        assert!(!holds(&Condition::AccountIs(2)));
    }

    #[test]
    fn bank_category_is_and_contains() {
        let is = |label: &str| Condition::BankCategoryIs(label.to_owned());
        let has = |part: &str| Condition::BankCategoryContains(part.to_owned());
        assert!(holds(&is("food & drink")));
        assert!(!holds(&is("food")));
        assert!(holds(&has("DRINK")));
        assert!(!holds(&has("gas")));
        let none = Facts {
            bank_category: None,
            ..row()
        };
        assert!(!is("food & drink").matches(&none));
        assert!(!has("drink").matches(&none));
    }

    #[test]
    fn a_matched_rule_carries_every_action() {
        let actions = vec![
            Action::SetCategory(3),
            Action::RenamePayee(4),
            Action::SendToReview,
            Action::AddTag(5),
            Action::MarkTransferTo(6),
        ];
        let set = RuleSet::new(vec![Rule {
            actions: actions.clone(),
            ..rule(1, 100, vec![Condition::PayeeIs(COFFEE)])
        }]);
        assert_eq!(set.first_match(&row()).unwrap().actions, actions);
    }

    #[test]
    fn all_conditions_must_match() {
        let both = |account| {
            rule(
                1,
                100,
                vec![Condition::PayeeIs(COFFEE), Condition::AccountIs(account)],
            )
        };
        assert!(both(CHECKING).matches(&row()));
        assert!(!both(2).matches(&row()));
        assert!(!rule(2, 100, Vec::new()).matches(&row()));
    }

    #[test]
    fn more_conditions_go_first() {
        let payee = rule(1, 1, vec![Condition::PayeeIs(COFFEE)]);
        let payee_and_text = rule(
            2,
            100,
            vec![
                Condition::DescriptionContains("demo".to_owned()),
                Condition::DescriptionContains("coffee".to_owned()),
            ],
        );
        assert_eq!(order(vec![payee, payee_and_text]), [2, 1]);
    }

    #[test]
    fn exact_goes_before_range_before_contains() {
        let contains = rule(1, 1, vec![regex("coffee")]);
        let range = rule(2, 50, vec![Condition::AmountDirection(Direction::Out)]);
        let exact = rule(3, 100, vec![Condition::PayeeIs(COFFEE)]);
        assert_eq!(order(vec![contains, range, exact]), [3, 2, 1]);
    }

    #[test]
    fn with_equal_exact_conditions_a_range_beats_a_contains() {
        let payee = || Condition::PayeeIs(COFFEE);
        let contains = rule(
            1,
            1,
            vec![payee(), Condition::BankCategoryContains("food".to_owned())],
        );
        let range = rule(
            2,
            100,
            vec![payee(), Condition::AmountBetween(money(-500), money(0))],
        );
        assert_eq!(order(vec![contains, range]), [2, 1]);
    }

    #[test]
    fn priority_then_age_break_ties() {
        let payee = |id, priority| rule(id, priority, vec![Condition::PayeeIs(COFFEE)]);
        assert_eq!(
            order(vec![payee(3, 100), payee(2, 100), payee(4, 10)]),
            [4, 2, 3]
        );
    }

    #[test]
    fn the_first_matching_rule_wins() {
        let set = RuleSet::new(vec![
            rule(1, 100, vec![Condition::AccountIs(CHECKING)]),
            rule(
                2,
                100,
                vec![Condition::PayeeIs(8), Condition::AccountIs(CHECKING)],
            ),
        ]);
        assert_eq!(set.first_match(&row()).unwrap().id, 1);
        assert!(RuleSet::default().first_match(&row()).is_none());
    }

    #[test]
    fn a_hostile_regex_finishes() {
        // Exponential for a backtracking engine; a linear one is done at once.
        let text = "a".repeat(100_000) + "!";
        let row = Facts {
            raw_description: &text,
            ..row()
        };
        assert!(!regex("^(a+)+$").matches(&row));
        assert!(!regex("(a|a)*b").matches(&row));
    }

    #[test]
    fn repeated_unicode_classes_are_usable() {
        assert!(holds(&regex(r"\w{4,20}")));
        assert!(holds(&regex(r"\p{L}{2,20} \d{4}$")));
    }

    #[test]
    fn unusable_patterns_are_refused() {
        let refused = |pattern: &str| Pattern::new(pattern).unwrap_err();
        assert!(matches!(refused("("), PatternError::Invalid(_)));
        assert!(matches!(refused(r"(a)\1"), PatternError::Invalid(_)));
        assert!(matches!(refused("a{1000}{1000}"), PatternError::Invalid(_)));
        assert_eq!(refused(""), PatternError::Empty);
        assert_eq!(refused(&"a".repeat(201)), PatternError::TooLong);
        assert_eq!(Pattern::new(&"é".repeat(200)).unwrap().as_str().len(), 400);
    }
}
