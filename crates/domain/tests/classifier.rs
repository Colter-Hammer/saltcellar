//! The classifier on made-up households: every payee, place and amount here is invented.

// Helper functions aren't #[test]s, so clippy.toml's allowance doesn't reach them.
#![allow(clippy::unwrap_used)]

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use domain::Money;
use domain::classifier::{Example, Model, Row, SUGGESTIONS, train};
use domain::payees::normalize;

const SEED: u64 = 7;

/// What a category's payees tend to be called, and what they cost (in cents, from and to).
/// Words shared between categories, and payees without any, keep it from being easy.
const KINDS: [(&[&str], (u64, u64)); 12] = [
    (&["COFFEE", "CAFE", "ESPRESSO", "BAKERY"], (300, 1_800)),
    (
        &["GRILL", "PIZZA", "TAQUERIA", "KITCHEN", "SUSHI"],
        (1_200, 9_000),
    ),
    (&["MARKET", "GROCERY", "FOODS", "FARMS"], (1_500, 22_000)),
    (&["FUEL", "GAS", "PETROLEUM", "MARKET"], (2_000, 7_500)),
    (&["PHARMACY", "DRUGS", "CLINIC", "DENTAL"], (800, 25_000)),
    (&["HARDWARE", "LUMBER", "SUPPLY", "GARDEN"], (900, 30_000)),
    (
        &["ELECTRIC", "WATER UTILITY", "ENERGY", "INTERNET"],
        (4_000, 20_000),
    ),
    (&["CINEMA", "THEATRE", "GAMES", "BOWLING"], (1_000, 8_000)),
    (&["AIRLINES", "HOTEL", "INN", "CAR RENTAL"], (8_000, 90_000)),
    (&["BOOKS", "TOYS", "SUPPLY", "GAMES"], (700, 12_000)),
    (&["VETERINARY", "PET SUPPLY", "KENNELS"], (2_000, 40_000)),
    (&["INSURANCE", "MUTUAL", "ASSURANCE"], (6_000, 35_000)),
];
const SYLLABLES: [&str; 20] = [
    "BRA", "VEN", "TOL", "MIR", "KES", "DOR", "LUN", "PEX", "ZAN", "FIR", "OSK", "WIL", "RUM",
    "TEV", "GLO", "NAR", "HUB", "QUI", "SOL", "YAR",
];

/// Repeatable numbers for the fake rows.
struct Dice(u64);

impl Dice {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % bound
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

/// A made-up transaction, its payee normalized as the pipeline does it.
struct Fake {
    payee: String,
    description: String,
    amount: Money,
    category: i64,
}

impl Fake {
    fn row(&self) -> Row<'_> {
        Row {
            payee: &self.payee,
            description: &self.description,
            amount: self.amount,
        }
    }

    fn example(&self) -> Example<'_> {
        Example {
            row: self.row(),
            category: self.category,
        }
    }
}

/// `payees` payees over `categories` categories (each kind of business is split over several
/// once there are more than twelve), a few with many rows and most with a few.
fn household(payees: usize, rows_each: usize, categories: usize, seed: u64) -> Vec<Fake> {
    let mut dice = Dice(seed);
    let mut rows = Vec::new();
    for number in 0..payees {
        // Some categories have far more payees than others.
        let category = dice.below(categories).min(dice.below(categories));
        let (names, (low, high)) = KINDS[category % KINDS.len()];
        let own: String = (0..2 + dice.below(2))
            .map(|_| dice.pick(&SYLLABLES))
            .collect();
        // One payee in four has a name that says nothing.
        let name = if dice.below(4) == 0 {
            own
        } else {
            format!("{own} {}", dice.pick(names))
        };
        let spread = usize::try_from(high - low).unwrap();
        let usual = low + dice.below(spread) as u64;
        // Around `rows_each` on average, up to eight times that.
        let count = 1 + rows_each * 8 / (1 + dice.below(payees.min(40)) + number % 8);
        for _ in 0..count {
            let prefix = dice.pick(&["", "", "", "SQ *", "TST* ", "POS DEBIT "]);
            let description = format!(
                "{prefix}{name} #{:04} {}",
                dice.below(10_000),
                100_000 + dice.below(900_000)
            );
            // One row in ten is filed somewhere else.
            let category = if dice.below(10) == 0 {
                dice.below(categories)
            } else {
                category
            };
            let cents = i64::try_from(usual + dice.below(500) as u64).unwrap();
            rows.push(Fake {
                payee: normalize(&description, None).payee,
                description,
                amount: Money::from_minor(-cents),
                category: 100 + i64::try_from(category).unwrap(),
            });
        }
    }
    rows
}

/// Splits off every fourth payee: what Review asks about is payees the model hasn't seen.
fn unseen(rows: Vec<Fake>) -> (Vec<Fake>, Vec<Fake>) {
    let mut payees: Vec<String> = rows.iter().map(|r| r.payee.clone()).collect();
    payees.sort();
    payees.dedup();
    let held_out: HashSet<String> = payees.into_iter().step_by(4).collect();
    rows.into_iter().partition(|r| !held_out.contains(&r.payee))
}

fn learn(rows: &[Fake]) -> Model {
    let examples: Vec<Example<'_>> = rows.iter().map(Fake::example).collect();
    train(&examples, SEED).unwrap()
}

/// The share of `rows` whose category is among the first `top` picks.
fn hit_rate(rows: &[Fake], top: usize, picks: impl Fn(&Fake) -> Vec<i64>) -> f64 {
    let hits = rows
        .iter()
        .filter(|r| picks(r).iter().take(top).any(|&c| c == r.category))
        .count();
    f64::from(u32::try_from(hits).unwrap()) / f64::from(u32::try_from(rows.len()).unwrap())
}

fn suggested(model: &Model, row: &Fake) -> Vec<i64> {
    model
        .predict(row.row())
        .iter()
        .map(|s| s.category)
        .collect()
}

/// The three most common categories.
fn majority(rows: &[Fake]) -> Vec<i64> {
    let mut counts: HashMap<i64, usize> = HashMap::new();
    for row in rows {
        *counts.entry(row.category).or_default() += 1;
    }
    let mut ranked: Vec<(i64, usize)> = counts.into_iter().collect();
    ranked.sort_by_key(|&(category, count)| (std::cmp::Reverse(count), category));
    ranked
        .into_iter()
        .map(|(category, _)| category)
        .take(SUGGESTIONS)
        .collect()
}

#[test]
fn the_top_three_beat_the_most_common_categories_on_payees_never_seen() {
    let (known, new) = unseen(household(160, 3, 12, 1));
    let model = learn(&known);
    let common = majority(&known);

    let (top_1, top_3) = (
        hit_rate(&new, 1, |row| suggested(&model, row)),
        hit_rate(&new, 3, |row| suggested(&model, row)),
    );
    let (common_1, common_3) = (
        hit_rate(&new, 1, |_| common.clone()),
        hit_rate(&new, 3, |_| common.clone()),
    );
    println!("top 1: {top_1:.2} vs {common_1:.2}, top 3: {top_3:.2} vs {common_3:.2}");
    assert!(top_3 > common_3 + 0.1, "top 3: {top_3:.2} vs {common_3:.2}");
    assert!(top_1 > common_1, "top 1: {top_1:.2} vs {common_1:.2}");
}

#[test]
fn predictions_are_three_categories_best_first_with_probabilities() {
    let rows = household(160, 3, 12, 1);
    let model = learn(&rows);
    let nothing = Row {
        payee: "",
        description: "",
        amount: Money::ZERO,
    };
    for row in rows.iter().map(Fake::row).chain([nothing]) {
        let picks = model.predict(row);
        assert_eq!(picks.len(), SUGGESTIONS);
        assert!(picks.is_sorted_by(|a, b| a.probability >= b.probability));
        assert!(
            picks
                .iter()
                .all(|p| p.probability > 0.0 && p.probability < 1.0)
        );
        assert!(picks.iter().map(|p| p.probability).sum::<f32>() <= 1.001);
        let distinct: HashSet<i64> = picks.iter().map(|p| p.category).collect();
        assert_eq!(distinct.len(), SUGGESTIONS);
    }
}

#[test]
fn the_same_rows_and_seed_train_the_same_model() {
    let rows = household(80, 3, 6, 1);
    let examples: Vec<Example<'_>> = rows.iter().map(Fake::example).collect();
    let bytes = |seed| train(&examples, seed).unwrap().to_bytes();
    assert_eq!(bytes(SEED), bytes(SEED));
    assert_ne!(bytes(SEED), bytes(SEED + 1));
}

#[test]
fn a_model_survives_being_stored() {
    let rows = household(80, 3, 6, 1);
    let model = learn(&rows);
    let stored = Model::from_bytes(&model.to_bytes()).unwrap();
    assert_eq!(stored, model);
    for row in &rows {
        assert_eq!(stored.predict(row.row()), model.predict(row.row()));
    }
}

/// What training costs at the size of a real household. By hand, since it takes a release build:
/// `cargo test --release -p domain --test classifier -- --ignored --nocapture`
#[test]
#[ignore = "a measurement, not a check"]
fn the_cost_of_training_on_years_of_rows() {
    for (payees, rows_each) in [(800, 20), (2_500, 25)] {
        let (known, new) = unseen(household(payees, rows_each, 36, 1));
        let start = Instant::now();
        let model = learn(&known);
        let took = start.elapsed();
        let start = Instant::now();
        let top_3 = hit_rate(&new, 3, |row| suggested(&model, row));
        println!(
            "{} rows of {} payees, 36 categories: trained in {took:.2?}, {} bytes; \
             {} predictions in {:.2?}, top 3 {top_3:.2}",
            known.len(),
            known.iter().map(|r| &r.payee).collect::<HashSet<_>>().len(),
            model.to_bytes().len(),
            new.len(),
            start.elapsed(),
        );
    }
}
