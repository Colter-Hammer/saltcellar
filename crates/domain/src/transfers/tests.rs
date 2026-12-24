//! Fake accounts and descriptions only.

use super::*;

const CHECKING: i64 = 1;
const CARD: i64 = 2;
const SAVINGS: i64 = 3;
/// Has no known number.
const WALLET: i64 = 4;

const TODAY: &str = "2026-03-10";

fn date(text: &str) -> Date {
    text.parse().unwrap()
}

fn account(id: i64, last_four: Option<&str>) -> Account {
    Account {
        id,
        last_four: last_four.map(str::to_owned),
    }
}

fn accounts() -> Vec<Account> {
    vec![
        account(CHECKING, Some("0011")),
        account(CARD, Some("0022")),
        account(SAVINGS, Some("0033")),
        account(WALLET, None),
    ]
}

fn leg(id: i64, account_id: i64, day: &str, minor: i64, text: &str) -> Leg {
    Leg {
        id,
        account_id,
        date: date(day),
        amount: Money::from_minor(minor),
        raw_description: text.to_owned(),
        pending: false,
        manual: false,
        marked_transfer: false,
    }
}

fn manual(leg: Leg) -> Leg {
    Leg {
        manual: true,
        ..leg
    }
}

fn marked(leg: Leg) -> Leg {
    Leg {
        marked_transfer: true,
        ..leg
    }
}

/// What's found among `legs`, which mustn't depend on their order.
fn run(legs: &[Leg]) -> Detection {
    let found = detect(legs, &accounts(), &BTreeSet::new(), date(TODAY));
    let reversed: Vec<Leg> = legs.iter().rev().cloned().collect();
    assert_eq!(
        detect(&reversed, &accounts(), &BTreeSet::new(), date(TODAY)),
        found
    );
    found
}

fn pairs(pairs: &[(i64, i64)]) -> Vec<Pair> {
    pairs.iter().map(|&(from, to)| Pair { from, to }).collect()
}

fn strong(found: &[(i64, i64)]) -> Detection {
    Detection {
        strong: pairs(found),
        ..Detection::default()
    }
}

fn weak(found: &[(i64, i64)]) -> Detection {
    Detection {
        weak: pairs(found),
        ..Detection::default()
    }
}

fn waiting(found: &[(i64, &str)]) -> Vec<Lone> {
    found
        .iter()
        .map(|&(id, until)| Lone {
            id,
            wait: Wait::Until(date(until)),
        })
        .collect()
}

/// A checking debit and a card credit of the same size, two days apart.
fn payment(out: &str, into: &str) -> [Leg; 2] {
    [
        leg(1, CHECKING, "2026-03-08", -12_500, out),
        leg(2, CARD, "2026-03-06", 12_500, into),
    ]
}

#[test]
fn the_only_candidates_with_transfer_like_text_are_strong() {
    for (out, into) in [
        ("DEMO BANK CARD 0022", "DEMO CREDIT"),
        ("DEMO BANK CARD xxxx0022", "DEMO CREDIT"),
        ("DEMO BANK CARD XXXX-0022", "DEMO CREDIT"),
        ("DEMO DEBIT", "FROM ...0011"),
        // Its own number beside the other's.
        ("DEMO FROM 0011 TO 0022", "DEMO CREDIT"),
        ("DEMO DEBIT", "PAYMENT - THANK YOU"),
        ("DEMO DEBIT", "Payment Thank You-Mobile"),
        ("Funds Transfer", "DEMO CREDIT"),
        ("DEMO BANK ONLINE PMT", "DEMO CREDIT"),
        ("DEMO XFER", "DEMO CREDIT"),
    ] {
        assert_eq!(run(&payment(out, into)), strong(&[(1, 2)]), "{out}, {into}");
    }
}

#[test]
fn actuals_transfer_mark_is_transfer_like() {
    let [out, into] = payment("DEMO DEBIT", "DEMO CREDIT");
    assert_eq!(run(&[marked(out), into]), strong(&[(1, 2)]));
}

#[test]
fn any_two_accounts_can_pair() {
    let found = run(&[
        leg(1, SAVINGS, "2026-03-08", -700, "TRANSFER"),
        leg(2, WALLET, "2026-03-08", 700, "DEMO DEPOSIT"),
    ]);
    assert_eq!(found, strong(&[(1, 2)]));
}

#[test]
fn without_transfer_like_text_a_pair_is_weak() {
    for (out, into) in [
        ("DEMO DEBIT", "DEMO CREDIT"),
        // Only whole words count.
        ("DEMO TRANSFERABLE GOODS", "DEMO SHIPMTS"),
        ("DEMO PAYMENT", "THANK YOU"),
        // A leg naming only its own account says nothing about the other.
        ("DEMO DEBIT 0011", "DEMO CREDIT 0022"),
    ] {
        assert_eq!(run(&payment(out, into)), weak(&[(1, 2)]), "{out}, {into}");
    }
}

#[test]
fn several_candidates_are_weak_and_the_closest_date_goes_first() {
    let found = run(&[
        leg(1, CHECKING, "2026-03-08", -5_000, "DEMO DEBIT"),
        leg(2, CARD, "2026-03-05", 5_000, "PAYMENT THANK YOU"),
        leg(3, SAVINGS, "2026-03-07", 5_000, "ONLINE TRANSFER"),
    ]);
    assert_eq!(
        found,
        Detection {
            weak: pairs(&[(1, 3)]),
            // Left over, but it still looks like a transfer.
            lone: waiting(&[(2, "2026-03-10")]),
            ..Detection::default()
        }
    );
}

#[test]
fn several_candidates_on_the_arriving_side_are_weak_too() {
    let found = run(&[
        leg(1, CHECKING, "2026-03-08", -5_000, "DEMO DEBIT"),
        leg(2, SAVINGS, "2026-03-06", -5_000, "TRANSFER"),
        leg(3, CARD, "2026-03-08", 5_000, "DEMO CREDIT"),
    ]);
    // Transfer-like text beats a closer date; the plain debit goes on through the pipeline.
    assert_eq!(found, weak(&[(2, 3)]));
}

#[test]
fn the_same_transfer_twice_is_two_weak_pairs() {
    let found = run(&[
        leg(1, CHECKING, "2026-03-08", -5_000, "TRANSFER TO 0033"),
        leg(2, CHECKING, "2026-03-08", -5_000, "TRANSFER TO 0033"),
        leg(3, SAVINGS, "2026-03-08", 5_000, "TRANSFER FROM 0011"),
        leg(4, SAVINGS, "2026-03-08", 5_000, "TRANSFER FROM 0011"),
    ]);
    assert_eq!(found, weak(&[(1, 3), (2, 4)]));
}

#[test]
fn two_same_day_transfers_to_different_accounts_are_told_apart_by_the_digits() {
    let found = run(&[
        leg(1, CHECKING, "2026-03-08", -5_000, "TRANSFER TO 0033"),
        leg(2, CHECKING, "2026-03-08", -5_000, "TRANSFER TO 0022"),
        leg(3, CARD, "2026-03-08", 5_000, "DEMO CREDIT"),
        leg(4, SAVINGS, "2026-03-08", 5_000, "DEMO CREDIT"),
    ]);
    assert_eq!(found, strong(&[(1, 4), (2, 3)]));
}

#[test]
fn a_vague_twin_makes_the_named_pair_weak_but_first() {
    let found = run(&[
        leg(1, CHECKING, "2026-03-08", -5_000, "TRANSFER"),
        leg(2, CHECKING, "2026-03-08", -5_000, "TRANSFER TO 0022"),
        leg(3, CARD, "2026-03-08", 5_000, "DEMO CREDIT"),
        leg(4, SAVINGS, "2026-03-08", 5_000, "DEMO CREDIT"),
    ]);
    assert_eq!(found, weak(&[(2, 3), (1, 4)]));
}

#[test]
fn naming_another_account_rules_the_pair_out() {
    // Whichever leg names it, and whatever else either says.
    let found = run(&payment("TRANSFER TO 0033", "PAYMENT THANK YOU"));
    assert_eq!(
        found,
        Detection {
            lone: waiting(&[(2, "2026-03-11"), (1, "2026-03-13")]),
            ..Detection::default()
        }
    );
    let found = run(&payment("DEMO DEBIT", "FROM 0033"));
    assert_eq!(
        found,
        Detection {
            lone: waiting(&[(2, "2026-03-11")]),
            ..Detection::default()
        }
    );
}

#[test]
fn only_a_households_digits_on_their_own_name_an_account() {
    for text in [
        "TRANSFER 9999",
        // The end of a reference number, and part of one.
        "TRANSFER REF 880033",
        "TRANSFER REF 0033A",
    ] {
        assert_eq!(run(&payment(text, "DEMO")), strong(&[(1, 2)]), "{text}");
    }
}

#[test]
fn the_year_of_a_date_isnt_an_account() {
    let mut accounts = accounts();
    accounts.push(account(5, Some("2026")));
    for (text, expected) in [
        ("TRANSFER 03/08/2026", strong(&[(1, 2)])),
        ("TRANSFER 2026-03-08", strong(&[(1, 2)])),
        (
            "TRANSFER 01-2026",
            Detection {
                lone: waiting(&[(1, "2026-03-13")]),
                ..Detection::default()
            },
        ),
    ] {
        let found = detect(
            &payment(text, "DEMO"),
            &accounts,
            &BTreeSet::new(),
            date(TODAY),
        );
        assert_eq!(found, expected, "{text}");
    }
}

#[test]
fn digits_two_accounts_share_neither_prove_nor_rule_out() {
    let mut accounts = accounts();
    accounts.push(account(5, Some("0022")));
    let detect = |legs: &[Leg]| detect(legs, &accounts, &BTreeSet::new(), date(TODAY));
    assert_eq!(detect(&payment("DEMO 0022", "DEMO")), weak(&[(1, 2)]));
    assert_eq!(detect(&payment("PMT 0022", "DEMO")), strong(&[(1, 2)]));
}

#[test]
fn legs_are_at_most_five_days_apart_either_first() {
    for (out, into, paired) in [
        ("2026-03-01", "2026-03-06", true),
        ("2026-03-06", "2026-03-01", true),
        ("2026-02-26", "2026-03-03", true),
        ("2026-03-01", "2026-03-07", false),
        ("2026-03-07", "2026-03-01", false),
    ] {
        let found = run(&[
            leg(1, CHECKING, out, -900, "DEMO DEBIT"),
            leg(2, CARD, into, 900, "DEMO CREDIT"),
        ]);
        let expected = if paired { weak(&[(1, 2)]) } else { weak(&[]) };
        assert_eq!(found, expected, "{out}, {into}");
    }
}

#[test]
fn a_candidate_outside_the_window_doesnt_count_against_a_pair() {
    let found = run(&[
        leg(1, CHECKING, "2026-03-01", -900, "TRANSFER"),
        leg(2, CARD, "2026-03-06", 900, "DEMO CREDIT"),
        leg(3, SAVINGS, "2026-03-07", 900, "DEMO CREDIT"),
    ]);
    assert_eq!(found, strong(&[(1, 2)]));
}

#[test]
fn amounts_must_be_equal_and_opposite_in_two_accounts() {
    let none = Detection::default();
    let two = |first: (i64, i64), second: (i64, i64)| {
        run(&[
            leg(1, first.0, "2026-03-01", first.1, "TRANSFER"),
            leg(2, second.0, "2026-03-01", second.1, "TRANSFER"),
        ])
    };
    // Their waits are over, so nothing is left of them.
    assert_eq!(two((CHECKING, -900), (CARD, 901)), none);
    assert_eq!(two((CHECKING, -900), (CARD, -900)), none);
    assert_eq!(two((CHECKING, -900), (CHECKING, 900)), none);
    assert_eq!(two((CHECKING, 0), (CARD, 0)), none);
    assert_eq!(two((CHECKING, i64::MIN), (CARD, i64::MAX)), none);
}

#[test]
fn a_manual_row_only_forms_weak_pairs_and_never_waits() {
    let [out, into] = payment("TRANSFER TO 0022", "PAYMENT THANK YOU");
    let typed = manual(out.clone());
    assert_eq!(run(&[typed.clone(), into.clone()]), weak(&[(1, 2)]));
    assert_eq!(run(&[out, manual(into)]), weak(&[(1, 2)]));
    assert_eq!(run(&[typed]), Detection::default());
}

#[test]
fn a_pending_leg_pairs_and_waits_like_a_posted_one() {
    let [out, into] = payment("DEMO DEBIT", "PAYMENT THANK YOU");
    let pending = Leg {
        pending: true,
        ..into
    };
    assert_eq!(run(&[out, pending.clone()]), strong(&[(1, 2)]));
    assert_eq!(run(&[pending]).lone, waiting(&[(2, "2026-03-11")]));
}

#[test]
fn a_transfer_like_leg_alone_waits_five_days_from_its_date() {
    let found = run(&[
        leg(1, CHECKING, "2026-03-04", -900, "TRANSFER"),
        leg(2, CHECKING, "2026-03-05", -800, "TRANSFER"),
        leg(3, CHECKING, "2026-03-10", -700, "DEMO CARD 0022"),
        leg(4, CHECKING, "2026-03-10", -600, "DEMO CAFE"),
        leg(5, CHECKING, "2026-03-10", -500, "DEMO CAFE 0011"),
        leg(6, CHECKING, "2026-03-10", 0, "TRANSFER"),
    ]);
    assert_eq!(
        found,
        Detection {
            lone: waiting(&[(2, "2026-03-10"), (3, "2026-03-15")]),
            ..Detection::default()
        }
    );
}

#[test]
fn a_marked_leg_alone_waits_for_the_household_however_old() {
    let found = run(&[marked(leg(1, CHECKING, "2024-01-05", -900, "DEMO DEBIT"))]);
    assert_eq!(
        found.lone,
        [Lone {
            id: 1,
            wait: Wait::Household
        }]
    );
}

#[test]
fn a_rejected_pair_is_never_found_again_and_is_no_rival() {
    let rejected = BTreeSet::from([Pair { from: 1, to: 2 }]);
    let find = |legs: &[Leg]| detect(legs, &accounts(), &rejected, date(TODAY));
    let mut legs = payment("DEMO", "DEMO").to_vec();
    assert_eq!(find(&legs), Detection::default());

    // The real other side is the only candidate left, so its text is enough.
    legs.push(leg(3, SAVINGS, "2026-03-08", 12_500, "PMT"));
    assert_eq!(find(&legs), strong(&[(1, 3)]));
}
