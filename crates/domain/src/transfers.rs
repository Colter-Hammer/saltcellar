//! Transfer detection, step 2 of the categorization pipeline
//! (docs/spec/m3-categorization-review.md#2-transfer-detection): which rows are the two legs of
//! money moved between the household's own accounts. A strong pair matches by itself, a weak one
//! waits for the household as a Transfer candidate, and a transfer-like row with no partner waits
//! a few days for one.
//!
//! Pure: the caller loads the rows and stores what comes back. A wrong strong pair silently hides
//! spending, so anything ambiguous is weak.

use std::collections::{BTreeMap, BTreeSet};

use crate::{Date, Money};

/// Days apart two legs may be, either one first; also how long a lone leg waits after its date.
const WINDOW_DAYS: i32 = 5;

/// Phrases that make a description transfer-like *(agent)*, as lowercase whole words in a row,
/// whatever punctuation is between them. "Funds Transfer" and the like are covered by
/// "transfer". Bare "autopay" and "card payment" are left out: bills and purchases say them too.
const TRANSFER_PHRASES: &[&str] = &[
    "transfer",
    "xfer",
    "pmt",
    "payment thank you",
    "thank you for your payment",
    "payment received",
    "credit card payment",
    "credit crd",
    "crcardpmt",
];

/// One of the household's accounts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: i64,
    /// The last four digits of its number, where known (see [`crate::ofx::last_four`]).
    pub last_four: Option<String>,
}

/// A row that could be one leg of a transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leg {
    pub id: i64,
    pub account_id: i64,
    pub date: Date,
    pub amount: Money,
    pub raw_description: String,
    /// Not posted yet. It makes no difference here: a pending leg pairs at once, by the same rules.
    pub pending: bool,
    /// The household typed it in (`source = 'manual'`): never matched automatically.
    pub manual: bool,
    /// The Actual import marked it Transfer (`source_disposition = 'transfer'`).
    pub marked_transfer: bool,
}

/// Two legs, by row id: the money left `from` and arrived in `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pair {
    pub from: i64,
    pub to: i64,
}

/// A transfer-like row with no partner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lone {
    pub id: i64,
    pub wait: Wait,
}

/// How long a lone leg stays out of the rest of the pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    /// Through this day (`awaiting_transfer_until`), the last a partner could be dated.
    Until(Date),
    /// Until the household decides: Actual marked it Transfer, so it's never categorized
    /// automatically.
    Household,
}

/// What [`detect`] found. No row is in it twice; a row that isn't in it goes on through the
/// pipeline.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Detection {
    /// Matched automatically.
    pub strong: Vec<Pair>,
    /// Transfer candidates, for the household to confirm or reject.
    pub weak: Vec<Pair>,
    pub lone: Vec<Lone>,
}

/// How well the text backs a pair, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Evidence {
    /// A leg names the other leg's account.
    Named,
    /// A leg has a transfer phrase or Actual's mark.
    TransferLike,
    Nothing,
}

/// A leg with its text read once.
struct Read<'a> {
    leg: &'a Leg,
    /// The household accounts' last four digits its description names.
    names: BTreeSet<&'a str>,
    /// It has a transfer phrase, or Actual's mark.
    says_transfer: bool,
}

/// Two legs that fit by amount, date and account, neither naming a third account.
struct Candidate<'a> {
    out: &'a Read<'a>,
    into: &'a Read<'a>,
    evidence: Evidence,
}

/// The household's last four digits, and how many accounts share each.
struct Digits<'a> {
    by_account: BTreeMap<i64, &'a str>,
    holders: BTreeMap<&'a str, usize>,
}

impl<'a> Digits<'a> {
    fn new(accounts: &'a [Account]) -> Self {
        let by_account: BTreeMap<i64, &str> = accounts
            .iter()
            .filter_map(|account| Some((account.id, account.last_four.as_deref()?)))
            .collect();
        let mut holders = BTreeMap::new();
        for digits in by_account.values() {
            *holders.entry(*digits).or_default() += 1;
        }
        Digits {
            by_account,
            holders,
        }
    }

    fn read(&self, leg: &'a Leg) -> Read<'a> {
        Read {
            leg,
            names: four_digit_numbers(&leg.raw_description)
                .filter(|digits| self.holders.contains_key(digits))
                .collect(),
            says_transfer: leg.marked_transfer || has_transfer_phrase(&leg.raw_description),
        }
    }

    fn of(&self, leg: &Read) -> Option<&'a str> {
        self.by_account.get(&leg.leg.account_id).copied()
    }

    /// `leg` names `other`'s account. Digits two accounts share don't say which one is meant.
    fn names(&self, leg: &Read, other: &Read) -> bool {
        self.of(other)
            .is_some_and(|digits| leg.names.contains(digits) && self.holders[digits] == 1)
    }

    /// `leg` alone looks like a transfer: its text says so, or names an account other than its own.
    fn transfer_like(&self, leg: &Read) -> bool {
        leg.says_transfer || leg.names.iter().any(|digits| Some(*digits) != self.of(leg))
    }

    /// The pair `out` and `into` make, if they can be one transfer.
    fn candidate(&self, out: &'a Read<'a>, into: &'a Read<'a>) -> Option<Candidate<'a>> {
        let own = [self.of(out), self.of(into)];
        let names_a_third = [out, into]
            .iter()
            .any(|leg| leg.names.iter().any(|digits| !own.contains(&Some(*digits))));
        if out.leg.account_id == into.leg.account_id
            || out.leg.date.days_until(into.leg.date).abs() > WINDOW_DAYS
            || names_a_third
        {
            return None;
        }
        let evidence = if self.names(out, into) || self.names(into, out) {
            Evidence::Named
        } else if out.says_transfer || into.says_transfer {
            Evidence::TransferLike
        } else {
            Evidence::Nothing
        };
        Some(Candidate {
            out,
            into,
            evidence,
        })
    }
}

/// Finds the transfers among `legs`.
///
/// - `legs`: the new rows, plus every row within five days of them that could still become a leg,
///   so that rivals are counted. Leave out rows that are already a leg or that the household
///   categorized.
/// - `accounts`: every household account, closed and balances-only ones too, so that a
///   description naming one of them rules out the others.
/// - `rejected`: pairs the household said aren't transfers. They're never found again, and aren't
///   rivals; either row can still pair with another.
/// - `today`: in the household timezone; a lone leg past its wait isn't returned.
///
/// A row can be in only one stored transfer, so weak pairs never share a leg *(agent)*: of the
/// possible pairs, the one whose text names the account goes first, then transfer-like text, then
/// the closest dates, then the oldest rows. The result doesn't depend on the order of `legs`.
#[must_use]
pub fn detect(
    legs: &[Leg],
    accounts: &[Account],
    rejected: &BTreeSet<Pair>,
    today: Date,
) -> Detection {
    let digits = Digits::new(accounts);
    let mut reads: Vec<Read> = legs.iter().map(|leg| digits.read(leg)).collect();
    reads.sort_by_key(|read| (read.leg.date, read.leg.id));

    let mut arrivals: BTreeMap<Money, Vec<&Read>> = BTreeMap::new();
    for read in reads.iter().filter(|r| r.leg.amount > Money::ZERO) {
        arrivals.entry(read.leg.amount).or_default().push(read);
    }
    let mut candidates: Vec<Candidate> = reads
        .iter()
        .filter(|read| read.leg.amount.is_negative())
        .filter_map(|out| Some((out, arrivals.get(&out.leg.amount.checked_neg()?)?)))
        .flat_map(|(out, into)| into.iter().map(move |into| (out, *into)))
        .filter(|(out, into)| {
            !rejected.contains(&Pair {
                from: out.leg.id,
                to: into.leg.id,
            })
        })
        .filter_map(|(out, into)| digits.candidate(out, into))
        .collect();

    let mut rivals: BTreeMap<i64, usize> = BTreeMap::new();
    for candidate in &candidates {
        *rivals.entry(candidate.out.leg.id).or_default() += 1;
        *rivals.entry(candidate.into.leg.id).or_default() += 1;
    }

    // Stable, so the oldest rows stay first among equals.
    candidates.sort_by_key(|c| {
        let days = c.out.leg.date.days_until(c.into.leg.date).abs();
        (c.evidence, days)
    });
    let mut found = Detection::default();
    let mut taken: BTreeSet<i64> = BTreeSet::new();
    for Candidate {
        out,
        into,
        evidence,
    } in &candidates
    {
        let pair = Pair {
            from: out.leg.id,
            to: into.leg.id,
        };
        if taken.contains(&pair.from) || taken.contains(&pair.to) {
            continue;
        }
        taken.extend([pair.from, pair.to]);
        let only = rivals[&pair.from] == 1 && rivals[&pair.to] == 1;
        let manual = out.leg.manual || into.leg.manual;
        if only && !manual && *evidence != Evidence::Nothing {
            found.strong.push(pair);
        } else {
            found.weak.push(pair);
        }
    }

    found.lone = reads
        .iter()
        .filter(|read| !taken.contains(&read.leg.id) && !read.leg.manual)
        .filter(|read| !read.leg.amount.is_zero() && digits.transfer_like(read))
        .filter_map(|read| {
            Some(Lone {
                id: read.leg.id,
                wait: wait(read.leg, today)?,
            })
        })
        .collect();
    found
}

/// How long `leg` waits for a partner; `None` when its wait is over.
fn wait(leg: &Leg, today: Date) -> Option<Wait> {
    if leg.marked_transfer {
        return Some(Wait::Household);
    }
    let until = leg.date.plus_days(WINDOW_DAYS)?;
    (today <= until).then_some(Wait::Until(until))
}

fn has_transfer_phrase(text: &str) -> bool {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    let text = format!(" {} ", words.join(" "));
    TRANSFER_PHRASES
        .iter()
        .any(|phrase| text.contains(&format!(" {phrase} ")))
}

/// The numbers in `text` that could be an account's last four digits *(agent)*: exactly four
/// digits ending a word ("0042", "x0042", "XXXX-0042"). The end of a longer number isn't one,
/// since that's far more often a reference number, and neither is the year of a full date.
fn four_digit_numbers(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '/'))
        .filter(|chunk| !is_full_date(chunk))
        .flat_map(|chunk| chunk.split(['-', '/']))
        .filter_map(|word| word.rsplit(|c: char| !c.is_ascii_digit()).next())
        .filter(|digits| digits.len() == 4)
}

/// "01/02/2026" or "2026-01-02".
fn is_full_date(chunk: &str) -> bool {
    let parts: Vec<&str> = chunk.split(['-', '/']).collect();
    let numbers = parts
        .iter()
        .all(|part| part.chars().all(|c| c.is_ascii_digit()));
    let lengths: Vec<usize> = parts.iter().map(|part| part.len()).collect();
    numbers && matches!(lengths[..], [1..=2, 1..=2, 4] | [4, 1..=2, 1..=2])
}

#[cfg(test)]
mod tests;
