//! The classifier, step 6 of the categorization pipeline
//! (docs/spec/m3-categorization-review.md#6-classifier-suggestions-only): for a row whose payee
//! has no usable history, the three likeliest categories, learned from every categorized row.
//!
//! It only suggests. Nothing here decides or applies a category, and callers must not either:
//! no confidence it gives is high enough to skip Review.
//!
//! How it works, all of it by hand (ADR-0001):
//!
//! 1. **Features.** The payee and the raw description are cut into character n-grams, weighted
//!    by TF-IDF; the amount adds its direction and its size band. Pieces of words are what a
//!    never-seen payee shares with known ones ("…coffee", "…fuel").
//! 2. **Multinomial logistic regression** on those features, trained by stochastic gradient
//!    descent with L2 regularization.
//! 3. **Calibration.** The model is used on payees it hasn't seen, where it is less sure than on
//!    its own training rows, so one payee in five is held out once to measure how far to
//!    soften its probabilities (temperature scaling).
//!
//! The same examples in the same order with the same seed give the same model, byte for byte, on
//! one build of the app.

use std::cmp::Reverse;
use std::collections::HashMap;

use crate::Money;

/// N-gram lengths, in characters. A word counts its edges as characters, so short words and
/// word starts and ends have n-grams of their own.
const NGRAMS: std::ops::RangeInclusive<usize> = 3..=5;
/// A digit run at least this long is an id or a phone number: every one reads as the same `#`.
/// Shorter ones can be a name ("76").
const ID_DIGITS: usize = 4;
/// A feature must be in this many examples to be learned from.
const MIN_EXAMPLES: u32 = 2;
/// At most this many features, the most common ones, which bounds the size of the model.
const MAX_FEATURES: usize = 20_000;
/// How much each field counts, as the length of its part of the feature vector.
const PAYEE_WEIGHT: f32 = 1.0;
const DESCRIPTION_WEIGHT: f32 = 1.0;
const AMOUNT_WEIGHT: f32 = 0.5;

/// Passes over the examples.
const EPOCHS: usize = 20;
/// The first step's size; steps shrink evenly to zero by the last one.
const LEARNING_RATE: f32 = 1.0;
/// L2 regularization, divided by the number of examples.
const L2: f32 = 0.5;

/// One payee in this many is held out to calibrate.
const HELD_OUT: usize = 5;
/// Fewer held-out payees than this say too little to calibrate on.
const MIN_HELD_OUT: usize = 10;

/// The range calibration looks in: from nearly even odds to more certain than trained.
const SHARPNESS: (f32, f32) = (0.05, 3.0);

/// How many categories [`Model::predict`] suggests at most.
pub const SUGGESTIONS: usize = 3;

/// What the classifier reads of a transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row<'a> {
    /// The payee's name: what [`crate::payees::normalize`] made of the bank text, or the
    /// household's own name for it.
    pub payee: &'a str,
    /// The bank's raw text; empty when there is none.
    pub description: &'a str,
    /// Signed, as stored: money out is negative.
    pub amount: Money,
}

/// A categorized transaction to learn from.
///
/// Leave out what has no single category to suggest: split rows, transfers and uncategorized
/// rows, and rows in hidden categories, since any category learned from can be suggested.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Example<'a> {
    pub row: Row<'a>,
    /// The category's id.
    pub category: i64,
}

/// A category to offer in Review.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Suggestion {
    /// The category's id. It may have been deleted since the model was trained.
    pub category: i64,
    /// How likely it is to be right, 0 to 1.
    pub probability: f32,
}

impl Suggestion {
    /// The probability in whole percent, rounded.
    #[must_use]
    pub fn percent(&self) -> u32 {
        (1..=100_u8)
            .rev()
            .find(|&percent| self.probability * 100.0 + 0.5 >= f32::from(percent))
            .map_or(0, u32::from)
    }
}

/// A trained classifier. [`Model::to_bytes`] and [`Model::from_bytes`] store it.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    /// The categories' ids, ascending.
    categories: Vec<i64>,
    /// How common each category is, as a log probability: what's left when a row says nothing.
    bias: Vec<f32>,
    vocabulary: Vocabulary,
    /// One run of weights per feature, one weight per category.
    weights: Vec<f32>,
    /// What a row's own evidence is multiplied by before it is added to the bias
    /// (1 / temperature). The bias isn't: it already is how common the categories are.
    sharpness: f32,
}

impl Model {
    /// The likeliest categories for `row`, best first: three, or two when the model knows only two.
    #[must_use]
    pub fn predict(&self, row: Row<'_>) -> Vec<Suggestion> {
        let mut scores = self.bias.clone();
        let vector = self.vocabulary.vector(row);
        add_weighted(&mut scores, &self.weights, &vector, self.sharpness);
        softmax(&mut scores);
        let mut ranked: Vec<Suggestion> = self
            .categories
            .iter()
            .zip(scores)
            .map(|(&category, probability)| Suggestion {
                category,
                probability,
            })
            .collect();
        // A stable sort: ties stay in id order.
        ranked.sort_by(|a, b| b.probability.total_cmp(&a.probability));
        ranked.truncate(SUGGESTIONS);
        ranked
    }
}

/// Learns from `examples`; `seed` picks the order they're visited in and the payees held out.
///
/// `None` when they cover fewer than two categories: there is nothing to tell apart yet.
#[must_use]
pub fn train(examples: &[Example<'_>], seed: u64) -> Option<Model> {
    let mut categories: Vec<i64> = examples.iter().map(|e| e.category).collect();
    categories.sort_unstable();
    categories.dedup();
    if categories.len() < 2 {
        return None;
    }
    let mut random = Random(seed);
    let sharpness = calibrate(&categories, examples, &mut random);
    let mut model = fit(&categories, examples, &mut random);
    model.sharpness = sharpness;
    Some(model)
}

// Features

/// Where a feature comes from; the same letters in two fields are two features.
#[derive(Clone, Copy)]
enum Field {
    Payee = 1,
    Description = 2,
    Amount = 3,
}

/// A feature's name: a hash of its field and its text. Models are stored, so this must not
/// change without a new [`VERSION`]. 64 bits make a clash between a household's n-grams
/// (some ten thousand) practically impossible.
fn feature(field: Field, text: impl IntoIterator<Item = char>) -> u64 {
    // FNV-1a, a character at a time.
    let step = |hash: u64, value: u32| (hash ^ u64::from(value)).wrapping_mul(0x0100_0000_01b3);
    text.into_iter()
        .map(u32::from)
        .fold(step(0xcbf2_9ce4_8422_2325, field as u32), step)
}

/// The words of `text`, in lower case, without punctuation and with ids folded.
fn words(text: &str) -> Vec<Vec<char>> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut folded = Vec::new();
            for run in word
                .chars()
                .flat_map(char::to_lowercase)
                .collect::<Vec<_>>()
                .chunk_by(|a, b| a.is_ascii_digit() == b.is_ascii_digit())
            {
                if run[0].is_ascii_digit() && run.len() >= ID_DIGITS {
                    folded.push('#');
                } else {
                    folded.extend_from_slice(run);
                }
            }
            folded
        })
        .collect()
}

/// The character n-grams of `text`, word by word, repeats included.
fn ngrams(field: Field, text: &str) -> Vec<u64> {
    let mut found = Vec::new();
    for word in words(text) {
        let mut padded = vec![' '];
        padded.extend(word);
        padded.push(' ');
        for n in NGRAMS {
            found.extend(
                padded
                    .windows(n)
                    .map(|gram| feature(field, gram.iter().copied())),
            );
        }
    }
    found
}

/// The amount's direction, and its direction with its size band. A band is a power of two of
/// minor units, so it suits any currency: for USD, …, $5.12 to $10.23, $10.24 to $20.47, ….
fn amount_features(amount: Money) -> Vec<u64> {
    let direction = match amount.minor() {
        0 => '0',
        minor if minor < 0 => '-',
        _ => '+',
    };
    let band = amount.minor().unsigned_abs().bit_width();
    vec![
        feature(Field::Amount, [direction]),
        feature(
            Field::Amount,
            [direction].into_iter().chain(band.to_string().chars()),
        ),
    ]
}

/// The features of each field of `row`, with the field's weight.
fn fields(row: Row<'_>) -> [(Vec<u64>, f32); 3] {
    [
        (ngrams(Field::Payee, row.payee), PAYEE_WEIGHT),
        (
            ngrams(Field::Description, row.description),
            DESCRIPTION_WEIGHT,
        ),
        (amount_features(row.amount), AMOUNT_WEIGHT),
    ]
}

/// Each distinct feature with how often it's there, in order.
fn counted(mut features: Vec<u64>) -> Vec<(u64, u32)> {
    features.sort_unstable();
    features
        .chunk_by(|a, b| a == b)
        .map(|run| (run[0], u32::try_from(run.len()).unwrap_or(u32::MAX)))
        .collect()
}

/// The features a model knows, with their inverse document frequencies: a feature in few
/// examples says more than one in most of them.
#[derive(Debug, Clone, PartialEq)]
struct Vocabulary {
    /// Ascending; a feature's place here is its index.
    features: Vec<u64>,
    idf: Vec<f32>,
    /// What a feature that isn't here counts as.
    unknown_idf: f32,
}

impl Vocabulary {
    fn of(examples: &[Example<'_>]) -> Self {
        let mut found: HashMap<u64, u32> = HashMap::new();
        for example in examples {
            for (features, _) in fields(example.row) {
                for (feature, _) in counted(features) {
                    *found.entry(feature).or_default() += 1;
                }
            }
        }
        let mut kept: Vec<(u64, u32)> = found
            .into_iter()
            .filter(|&(_, examples)| examples >= MIN_EXAMPLES)
            .collect();
        // Most common first; a tie goes to the lower hash, so the cut is always the same.
        kept.sort_unstable_by_key(|&(feature, examples)| (Reverse(examples), feature));
        kept.truncate(MAX_FEATURES);
        kept.sort_unstable();

        let all = to_f32(examples.len());
        let idf = |with: f32| ((1.0 + all) / (1.0 + with)).ln() + 1.0;
        Vocabulary {
            idf: kept.iter().map(|&(_, n)| idf(to_f32(n as usize))).collect(),
            features: kept.into_iter().map(|(feature, _)| feature).collect(),
            unknown_idf: idf(0.0),
        }
    }

    /// The TF-IDF vector of `row`: the index and value of each feature it has.
    ///
    /// Each field's part is scaled to the field's weight, unknown features included, so the
    /// less of a row the model recognizes, the closer it stays to how common each category is.
    fn vector(&self, row: Row<'_>) -> Vec<(usize, f32)> {
        let mut vector = Vec::new();
        for (features, weight) in fields(row) {
            let start = vector.len();
            let mut squares = 0.0;
            for (feature, times) in counted(features) {
                let frequency = 1.0 + to_f32(times as usize).ln();
                let known = self.features.binary_search(&feature).ok();
                let value = frequency * known.map_or(self.unknown_idf, |at| self.idf[at]);
                squares += value * value;
                vector.extend(known.map(|at| (at, value)));
            }
            // Zero only for a field without features, which has nothing to scale.
            let scale = weight / squares.sqrt();
            for (_, value) in &mut vector[start..] {
                *value *= scale;
            }
        }
        vector
    }
}

// Training

/// Trains on `examples`, with probabilities as they come (sharpness 1). Every one of
/// `categories` (ascending) gets a place, even when no example has it.
fn fit(categories: &[i64], examples: &[Example<'_>], random: &mut Random) -> Model {
    let vocabulary = Vocabulary::of(examples);
    let count = categories.len();
    let rows: Vec<(Vec<(usize, f32)>, usize)> = examples
        .iter()
        .map(|e| {
            let category = categories.partition_point(|&id| id < e.category);
            (vocabulary.vector(e.row), category)
        })
        .collect();

    // One more than counted, so that no category starts out impossible.
    let mut seen = vec![1; count];
    for (_, category) in &rows {
        seen[*category] += 1;
    }
    let total = to_f32(count + rows.len());

    let mut model = Model {
        categories: categories.to_vec(),
        bias: seen.iter().map(|&n| (to_f32(n) / total).ln()).collect(),
        weights: vec![0.0; vocabulary.features.len() * count],
        vocabulary,
        sharpness: 1.0,
    };

    // L2 shrinks every weight at every step. Rather than touch them all, the shrinking is kept
    // in one factor: the real weights are `shrink * model.weights`.
    let mut shrink = 1.0_f32;
    let l2 = L2 / to_f32(rows.len());
    let steps = to_f32(EPOCHS * rows.len());
    let mut step = 0.0_f32;
    let mut order: Vec<usize> = (0..rows.len()).collect();
    for _ in 0..EPOCHS {
        random.shuffle(&mut order);
        for &at in &order {
            let (vector, category) = &rows[at];
            let rate = LEARNING_RATE * (1.0 - step / steps);
            step += 1.0;

            // The loss's slope for each category's score: its probability, less 1 for the right one.
            let mut slopes = model.bias.clone();
            add_weighted(&mut slopes, &model.weights, vector, shrink);
            softmax(&mut slopes);
            slopes[*category] -= 1.0;

            shrink *= 1.0 - rate * l2;
            for &(feature, value) in vector {
                let weights = &mut model.weights[feature * count..][..count];
                for (weight, slope) in weights.iter_mut().zip(&slopes) {
                    *weight -= rate * slope * value / shrink;
                }
            }
        }
    }
    for weight in &mut model.weights {
        *weight *= shrink;
    }
    model
}

/// How much to soften (or sharpen) what a row's features say so that a model's probabilities hold for payees
/// it hasn't seen: trains on four payees in five and fits the factor to the fifth.
fn calibrate(categories: &[i64], examples: &[Example<'_>], random: &mut Random) -> f32 {
    let mut payees: Vec<&str> = examples.iter().map(|e| e.row.payee).collect();
    payees.sort_unstable();
    payees.dedup();
    random.shuffle(&mut payees);
    payees.truncate(payees.len() / HELD_OUT);
    if payees.len() < MIN_HELD_OUT {
        return 1.0;
    }
    payees.sort_unstable();
    let (mut held_out, kept): (Vec<Example<'_>>, Vec<Example<'_>>) = examples
        .iter()
        .partition(|e| payees.binary_search(&e.row.payee).is_ok());
    // One row for each payee, like the first sightings the model is asked about.
    held_out.sort_by_key(|e| e.row.payee);
    held_out.dedup_by_key(|e| e.row.payee);

    let model = fit(categories, &kept, random);
    let rows: Vec<(Vec<f32>, usize)> = held_out
        .iter()
        .map(|e| {
            let category = categories.partition_point(|&id| id < e.category);
            let mut evidence = vec![0.0; categories.len()];
            let vector = model.vocabulary.vector(e.row);
            add_weighted(&mut evidence, &model.weights, &vector, 1.0);
            (evidence, category)
        })
        .collect();
    // How surprised the model is by the right answers (the log loss).
    let loss = |sharpness: f32| -> f32 {
        rows.iter()
            .map(|(evidence, category)| {
                let mut scores: Vec<f32> = model
                    .bias
                    .iter()
                    .zip(evidence)
                    .map(|(bias, evidence)| bias + sharpness * evidence)
                    .collect();
                softmax(&mut scores);
                -scores[*category].max(f32::MIN_POSITIVE).ln()
            })
            .sum()
    };
    // The loss has a single dip, so thirds of the range can be ruled out in turn.
    let (mut low, mut high) = SHARPNESS;
    for _ in 0..20 {
        let third = (high - low) / 3.0;
        if loss(low + third) <= loss(high - third) {
            high -= third;
        } else {
            low += third;
        }
    }
    f32::midpoint(low, high)
}

/// Adds `scale` times the weights of the features in `vector` to `scores`.
fn add_weighted(scores: &mut [f32], weights: &[f32], vector: &[(usize, f32)], scale: f32) {
    let count = scores.len();
    for &(feature, value) in vector {
        for (score, weight) in scores.iter_mut().zip(&weights[feature * count..][..count]) {
            *score += scale * value * weight;
        }
    }
}

/// Turns scores into probabilities that add up to 1.
fn softmax(scores: &mut [f32]) {
    let top = scores.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut total = 0.0;
    for score in &mut *scores {
        *score = (*score - top).exp();
        total += *score;
    }
    for score in scores {
        *score /= total;
    }
}

/// Counts and lengths here are far below where an `f32` stops being exact enough.
#[allow(clippy::cast_precision_loss)]
fn to_f32(count: usize) -> f32 {
    count as f32
}

/// `SplitMix64`: small, and the same numbers from the same seed on every machine. Not for secrets.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    /// Fisher-Yates.
    fn shuffle<T>(&mut self, items: &mut [T]) {
        let mut left = items.len();
        for bound in (2..=items.len() as u64).rev() {
            left -= 1;
            // Below `bound`, which came from a length.
            let pick = usize::try_from(self.next() % bound).unwrap_or(left);
            items.swap(left, pick);
        }
    }
}

// Storage

/// The first bytes of a stored model. The number goes up whenever the layout or what a feature
/// means changes, so that an older model is refused and retrained, not misread.
const FORMAT: &[u8; 8] = b"catmodel";
const VERSION: u32 = 1;
/// Far above any number training comes up with, and far below where predicting would overflow.
const LARGEST_STORED: f32 = 1e6;

/// Why stored bytes aren't a usable model. Either way: train a new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ModelError {
    /// From a version of the app that built its models differently.
    #[error("the stored classifier model is from another version of the app")]
    OtherVersion,
    #[error("the stored classifier model is damaged")]
    Damaged,
}

impl Model {
    /// The model as bytes to store, little-endian: the format's name and version, how many
    /// categories and features there are, then each list in turn.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = FORMAT.to_vec();
        bytes.extend(VERSION.to_le_bytes());
        bytes.extend((self.categories.len() as u64).to_le_bytes());
        bytes.extend((self.vocabulary.features.len() as u64).to_le_bytes());
        bytes.extend(self.sharpness.to_le_bytes());
        bytes.extend(self.vocabulary.unknown_idf.to_le_bytes());
        bytes.extend(self.categories.iter().flat_map(|id| id.to_le_bytes()));
        bytes.extend(
            self.vocabulary
                .features
                .iter()
                .flat_map(|f| f.to_le_bytes()),
        );
        for list in [&self.bias, &self.vocabulary.idf, &self.weights] {
            bytes.extend(list.iter().flat_map(|value| value.to_le_bytes()));
        }
        bytes
    }

    /// Reads what [`Model::to_bytes`] wrote.
    ///
    /// # Errors
    /// When the bytes are another version's, or aren't a whole and sound model.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ModelError> {
        let mut reader = Reader(bytes);
        if reader.take::<8>()? != *FORMAT {
            return Err(ModelError::Damaged);
        }
        if u32::from_le_bytes(reader.take()?) != VERSION {
            return Err(ModelError::OtherVersion);
        }
        let categories = reader.length()?;
        let features = reader.length()?;
        let weights = categories
            .checked_mul(features)
            .ok_or(ModelError::Damaged)?;
        // In the order `to_bytes` wrote them.
        let sharpness = f32::from_le_bytes(reader.take()?);
        let unknown_idf = f32::from_le_bytes(reader.take()?);
        let categories = reader.list(categories, i64::from_le_bytes)?;
        let known = reader.list(features, u64::from_le_bytes)?;
        let bias = reader.list(categories.len(), f32::from_le_bytes)?;
        let idf = reader.list(features, f32::from_le_bytes)?;
        let weights = reader.list(weights, f32::from_le_bytes)?;
        let model = Model {
            categories,
            bias,
            vocabulary: Vocabulary {
                features: known,
                idf,
                unknown_idf,
            },
            weights,
            sharpness,
        };
        let sound = reader.0.is_empty()
            && model.categories.len() >= 2
            && model.categories.is_sorted_by(|a, b| a < b)
            && model.vocabulary.features.is_sorted_by(|a, b| a < b)
            // NaN is in no range, so these refuse it too.
            && (SHARPNESS.0..=SHARPNESS.1).contains(&model.sharpness)
            && [model.vocabulary.unknown_idf]
                .iter()
                .chain(&model.vocabulary.idf)
                .all(|idf| (1.0..=LARGEST_STORED).contains(idf))
            && model
                .bias
                .iter()
                .chain(&model.weights)
                .all(|value| value.abs() <= LARGEST_STORED);
        if sound {
            Ok(model)
        } else {
            Err(ModelError::Damaged)
        }
    }
}

/// What's left of a stored model to read.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], ModelError> {
        let (taken, rest) = self.0.split_first_chunk().ok_or(ModelError::Damaged)?;
        self.0 = rest;
        Ok(*taken)
    }

    fn length(&mut self) -> Result<usize, ModelError> {
        usize::try_from(u64::from_le_bytes(self.take()?)).map_err(|_| ModelError::Damaged)
    }

    /// `length` values. Stops at the end of the bytes, so a damaged length can't use up memory.
    fn list<T, const N: usize>(
        &mut self,
        length: usize,
        read: impl Fn([u8; N]) -> T,
    ) -> Result<Vec<T>, ModelError> {
        (0..length).map(|_| self.take().map(&read)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(payee: &str, cents: i64) -> Row<'_> {
        Row {
            payee,
            description: payee,
            amount: Money::from_minor(cents),
        }
    }

    fn small() -> Model {
        let examples = [
            ("Tolmir Coffee", -450, 1),
            ("Venkes Coffee", -520, 1),
            ("Dorlun Fuel", -4_100, 2),
            ("Pexzan Fuel", -3_900, 2),
        ]
        .map(|(payee, cents, category)| Example {
            row: row(payee, cents),
            category,
        });
        train(&examples, 1).unwrap()
    }

    #[test]
    fn words_drop_case_and_punctuation_and_fold_ids() {
        let folded = |text| -> Vec<String> {
            words(text)
                .iter()
                .map(|word| word.iter().collect())
                .collect()
        };
        assert_eq!(folded("SQ *Café, 76"), ["sq", "café", "76"]);
        assert_eq!(folded("REF123456X #0042"), ["ref#x", "#"]);
        assert_eq!(folded(" *- ").len(), 0);
    }

    #[test]
    fn ngrams_include_the_word_edges_and_differ_by_field() {
        // " ab ": " ab", "ab ", " ab ".
        assert_eq!(ngrams(Field::Payee, "Ab").len(), 3);
        assert_eq!(ngrams(Field::Payee, "Ab"), ngrams(Field::Payee, "AB!"));
        assert_ne!(ngrams(Field::Payee, "Ab"), ngrams(Field::Description, "Ab"));
    }

    #[test]
    fn amounts_share_a_band_within_a_power_of_two_and_a_direction() {
        let of = |cents| amount_features(Money::from_minor(cents));
        assert_eq!(of(-1_024), of(-2_047));
        assert_ne!(of(-1_024), of(-2_048));
        // The same direction, another band.
        assert_eq!(of(-1_024)[0], of(-2_048)[0]);
        assert_ne!(of(-1_024)[0], of(1_024)[0]);
        assert_ne!(of(0)[0], of(1)[0]);
        assert_eq!(of(i64::MIN).len(), 2);
    }

    #[test]
    fn a_row_that_says_nothing_known_gets_close_to_the_categories_own_shares() {
        let examples: Vec<Example<'_>> = [1, 1, 1, 2]
            .iter()
            .map(|&category| Example {
                row: row(if category == 1 { "Coffee" } else { "Fuel" }, -500),
                category,
            })
            .collect();
        let model = train(&examples, 1).unwrap();
        let known = model.predict(row("Coffee", -500))[0];
        let unknown = model.predict(row("Zyxwv", 900_000))[0];
        assert_eq!((known.category, unknown.category), (1, 1));
        assert!(unknown.probability < known.probability);
        assert!((unknown.probability - 4.0 / 6.0).abs() < 0.001);
    }

    #[test]
    fn calibration_leaves_the_categories_own_shares_alone() {
        // Enough payees to calibrate, and names so telling that it sharpens them.
        let names: Vec<(String, i64)> = (0..100_u8)
            .map(|n| {
                let own = [b'a' + n % 26, b'a' + n / 26, b'a' + n % 7].map(char::from);
                let (kind, category) = match n {
                    0..59 => ("Coffee", 1),
                    59..89 => ("Fuel", 2),
                    _ => ("Books", 3),
                };
                (format!("{}{}{} {kind}", own[0], own[1], own[2]), category)
            })
            .collect();
        let examples: Vec<Example<'_>> = names
            .iter()
            .map(|(name, category)| Example {
                row: row(name, -500),
                category: *category,
            })
            .collect();
        let model = train(&examples, 1).unwrap();
        assert!(model.sharpness > 1.5, "sharpness {}", model.sharpness);
        let picks = model.predict(row("", 900_000));
        for (pick, share) in picks.iter().zip([0.59, 0.30, 0.11]) {
            assert!((pick.probability - share).abs() < 0.02, "{picks:?}");
        }
    }

    #[test]
    fn a_probability_reads_as_whole_percent() {
        let percent = |probability| {
            Suggestion {
                category: 1,
                probability,
            }
            .percent()
        };
        assert_eq!(
            [0.0, 0.004, 0.006, 0.424, 0.426, 0.999, 1.0].map(percent),
            [0, 0, 1, 42, 43, 100, 100]
        );
    }

    #[test]
    fn fewer_than_two_categories_is_nothing_to_learn() {
        assert_eq!(train(&[], 1), None);
        let one = Example {
            row: row("Tolmir Coffee", -450),
            category: 1,
        };
        assert_eq!(train(&[one, one], 1), None);
    }

    #[test]
    fn a_model_of_two_categories_suggests_both() {
        let picks = small().predict(row("Wilrum Fuel", -4_000));
        assert_eq!(picks.iter().map(|p| p.category).collect::<Vec<_>>(), [2, 1]);
    }

    #[test]
    fn calibration_softens_what_doesnt_carry_over_to_new_payees() {
        // Sixty payees, half of each kind; `mixed` files every third under the other category.
        let sharpness = |mixed: bool| {
            let names: Vec<String> = (0..60_u8)
                .map(|n| {
                    let own = [b'a' + n % 26, b'a' + n / 26, b'a' + n % 7].map(char::from);
                    let kind = if n % 2 == 0 { "Coffee" } else { "Fuel" };
                    format!("{}{}{} {kind}", own[0], own[1], own[2])
                })
                .collect();
            let examples: Vec<Example<'_>> = (0_i64..)
                .zip(&names)
                .map(|(n, name)| Example {
                    row: row(name, -500),
                    category: if mixed && n % 3 == 0 {
                        1 - n % 2
                    } else {
                        n % 2
                    },
                })
                .collect();
            calibrate(&[0, 1], &examples, &mut Random(1))
        };
        let (clean, mixed) = (sharpness(false), sharpness(true));
        assert!(mixed < 1.0 && clean > 1.0, "clean {clean}, mixed {mixed}");
    }

    #[test]
    fn bytes_that_are_not_a_whole_model_are_refused() {
        let bytes = small().to_bytes();
        assert_eq!(Model::from_bytes(&bytes), Ok(small()));
        for length in 0..bytes.len() {
            assert_eq!(
                Model::from_bytes(&bytes[..length]),
                Err(ModelError::Damaged)
            );
        }
        let longer = [&bytes[..], &[0]].concat();
        assert_eq!(Model::from_bytes(&longer), Err(ModelError::Damaged));

        let with = |at: usize, new: &[u8]| {
            let mut changed = bytes.clone();
            changed[at..at + new.len()].copy_from_slice(new);
            Model::from_bytes(&changed)
        };
        assert_eq!(with(0, b"x"), Err(ModelError::Damaged));
        assert_eq!(
            with(8, &[VERSION.to_le_bytes()[0] + 1]),
            Err(ModelError::OtherVersion)
        );
        // The category and feature counts, then the sharpness.
        assert_eq!(with(12, &[0xff; 8]), Err(ModelError::Damaged));
        assert_eq!(
            with(20, &(u64::MAX / 16).to_le_bytes()),
            Err(ModelError::Damaged)
        );
        for sharpness in [f32::NAN, -1.0, 1e30] {
            assert_eq!(with(28, &sharpness.to_le_bytes()), Err(ModelError::Damaged));
        }
        // How rare an unknown feature is, then the last weight.
        assert_eq!(with(32, &0_f32.to_le_bytes()), Err(ModelError::Damaged));
        assert_eq!(
            with(bytes.len() - 4, &f32::MAX.to_le_bytes()),
            Err(ModelError::Damaged)
        );
    }
}
