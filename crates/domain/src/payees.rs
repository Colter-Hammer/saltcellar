//! The payee normalizer: bank text in, payee spelling out
//! (docs/spec/m3-categorization-review.md#1-normalize).
//!
//! Pure text work. [`normalize`] folds a bank description (or the payee name the bank supplied)
//! into one spelling; [`look_alikes`] lists existing payees a spelling resembles. Neither one
//! decides anything: merging is always the household's call.

/// What the payee is called when the text has nothing left after cleaning *(agent)*.
const UNKNOWN: &str = "Unknown";

/// Processor and card-network prefixes, uppercase, longest first where one starts another.
const PROCESSOR_PREFIXES: &[&str] = &[
    "SQ *",
    "SQ*",
    "TST *",
    "TST*",
    "PAYPAL *",
    "PAYPAL*",
    "PP*",
    "SP *",
    "SP*",
    "POS DEBIT ",
    "POS PURCHASE ",
    "POS ",
    "DEBIT CARD PURCHASE ",
    "CHECKCARD ",
    "PURCHASE AUTHORIZED ON ",
    "RECURRING PAYMENT ",
    "RECURRING ",
];

/// Words that open a numbered check.
const CHECK_WORDS: &[&str] = &["CHECK", "CHK", "CHEQUE"];

/// Words that say where cash came from, and words that say it left the account.
const CASH_SOURCES: &[&str] = &["ATM", "TELLER", "CASH"];
const CASH_WITHDRAWALS: &[&str] = &["WITHDRAWAL", "WITHDRAW", "WDL"];

/// Domain endings a bank tacks on after a merchant's name.
const DOMAIN_SUFFIXES: &[&str] = &["COM", "NET", "ORG"];

/// US state and district codes, for the trailing "CITY ST" a bank appends. CO (Colorado) is left
/// out: a trailing CO is far more often a business suffix ("DEMO POWER CO") (agent).
const STATES: &[&str] = &[
    "AL", "AK", "AZ", "AR", "CA", "CT", "DE", "DC", "FL", "GA", "HI", "ID", "IL", "IN", "IA", "KS",
    "KY", "LA", "ME", "MD", "MA", "MI", "MN", "MS", "MO", "MT", "NE", "NV", "NH", "NJ", "NM", "NY",
    "NC", "ND", "OH", "OK", "OR", "PA", "RI", "SC", "SD", "TN", "TX", "UT", "VT", "VA", "WA", "WV",
    "WI", "WY",
];

/// The starter always-review merchants (`categories::ALWAYS_REVIEW_PAYEES`) and the bank
/// spellings that land on them. A key is the leading one to three words of the cleaned text,
/// joined, with apostrophes dropped.
const MERCHANTS: &[(&str, &[&str])] = &[
    ("Amazon", &["AMAZON", "AMZN", "AMZNMKTP"]),
    ("Target", &["TARGET"]),
    ("Walmart", &["WALMART", "WMSUPERCENTER"]),
    ("Costco", &["COSTCO"]),
    ("Sam's Club", &["SAMSCLUB"]),
    ("Venmo", &["VENMO"]),
    ("eBay", &["EBAY"]),
];

/// A bank description folded into a payee spelling, with the raw text kept beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedPayee {
    /// The spelling to look up in `payee_aliases`, or to create as a new payee.
    pub payee: String,
    /// The bank's description as it came, trimmed: rule and classifier input.
    pub raw: String,
}

/// Folds bank text into a payee spelling. The bank-supplied payee name wins when it has
/// anything left after cleaning; otherwise the description is cleaned instead.
#[must_use]
pub fn normalize(description: &str, bank_payee: Option<&str>) -> NormalizedPayee {
    let payee = bank_payee
        .map(clean)
        .filter(|payee| !payee.is_empty())
        .or_else(|| Some(clean(description)).filter(|payee| !payee.is_empty()))
        .unwrap_or_else(|| UNKNOWN.to_owned());
    NormalizedPayee {
        payee,
        raw: description.trim().to_owned(),
    }
}

/// The existing payees that look like `payee`: they share its leading word (four letters or
/// more) or one's words begin the other's, or the two are a letter or two apart *(agent)*.
/// The same spelling isn't a look-alike. Candidates come back in the order given; nothing is
/// merged here.
pub fn look_alikes<'a, I>(payee: &str, existing: I) -> Vec<&'a str>
where
    I: IntoIterator<Item = &'a str>,
{
    let words = words_of(payee);
    existing
        .into_iter()
        .filter(|other| *other != payee && resembles(&words, &words_of(other)))
        .collect()
}

fn resembles(words: &[String], other: &[String]) -> bool {
    if words.is_empty() || other.is_empty() {
        return false;
    }
    let shared_lead = words[0] == other[0] && words[0].chars().count() >= 4;
    let one_begins_other = words.starts_with(other) || other.starts_with(words);
    let (a, b) = (words.concat(), other.concat());
    let shortest = a.chars().count().min(b.chars().count());
    let limit = if shortest >= 8 { 2 } else { 1 };
    shared_lead || one_begins_other || (shortest >= 4 && edit_distance(&a, &b) <= limit)
}

fn words_of(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('\'', "")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Levenshtein distance between two strings.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (diagonal + usize::from(ca != *cb))
                .min(above + 1)
                .min(row[j] + 1);
            diagonal = above;
        }
    }
    row[b.len()]
}

/// One text cleaned to a payee spelling; empty when nothing is left.
#[must_use]
pub fn clean(text: &str) -> String {
    let upper = text.to_uppercase();
    // Fixed-width bank fields put the location after a gap of spaces.
    let name_field = upper.trim().split("  ").next().unwrap_or_default();
    let tokens = tokens_of(strip_prefixes(name_field));
    if let Some(payee) = check_or_cash(&tokens) {
        return payee.to_owned();
    }
    let mut kept: Vec<&str> = tokens
        .iter()
        .enumerate()
        .filter(|&(i, token)| {
            !is_noise(&tokens, i, token) && (i == 0 || !DOMAIN_SUFFIXES.contains(token))
        })
        .map(|(_, token)| *token)
        .collect();
    // A trailing "CITY ST" goes, after at least one word of name (agent).
    if kept.len() >= 3 && kept.last().is_some_and(|last| STATES.contains(last)) {
        kept.truncate(kept.len() - 2);
    }
    if let Some(payee) = known_merchant(&kept) {
        return payee.to_owned();
    }
    kept.into_iter()
        .map(title_case)
        .collect::<Vec<_>>()
        .join(" ")
}

fn strip_prefixes(mut text: &str) -> &str {
    'again: loop {
        text = text.trim_start();
        for prefix in PROCESSOR_PREFIXES {
            if let Some(rest) = text.strip_prefix(prefix) {
                text = rest;
                continue 'again;
            }
        }
        return text;
    }
}

/// Words, apostrophes and ampersands kept inside them; everything else separates.
fn tokens_of(text: &str) -> Vec<&str> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '&'))
        .filter(|token| !token.is_empty())
        .collect()
}

fn is_digits(token: &str) -> bool {
    token.chars().all(|c| c.is_ascii_digit())
}

/// Store numbers, dates, long digit runs and order ids: digit-only tokens (a one- or two-digit
/// one stays only as the leading word of a name like "7 Palms") and any five-plus-character
/// token with a digit in it.
fn is_noise(tokens: &[&str], index: usize, token: &str) -> bool {
    if is_digits(token) {
        let leading_word =
            token.len() <= 2 && index == 0 && tokens.get(1).is_some_and(|next| !is_digits(next));
        return !leading_word;
    }
    token.len() >= 5 && token.chars().any(|c| c.is_ascii_digit())
}

/// "Check" for a numbered check, "Cash Withdrawal" for an ATM or teller withdrawal.
fn check_or_cash(tokens: &[&str]) -> Option<&'static str> {
    let numbered_check = matches!(
        tokens,
        [first, rest @ ..]
            if CHECK_WORDS.contains(first) && !rest.is_empty() && rest.iter().all(|t| is_digits(t))
    );
    let has_any = |words: &[&str]| tokens.iter().any(|token| words.contains(token));
    if numbered_check {
        Some("Check")
    } else if has_any(CASH_SOURCES) && has_any(CASH_WITHDRAWALS) {
        Some("Cash Withdrawal")
    } else {
        None
    }
}

fn known_merchant(tokens: &[&str]) -> Option<&'static str> {
    (1..=3)
        .filter_map(|count| tokens.get(..count))
        .find_map(|lead| {
            let key = lead.concat().replace('\'', "");
            MERCHANTS
                .iter()
                .find(|(_, keys)| keys.contains(&key.as_str()))
                .map(|(payee, _)| *payee)
        })
}

/// "FAKE CAFE" to "Fake Cafe"; a letter after `&` is a capital too, and one after an
/// apostrophe isn't ("Sam's").
fn title_case(token: &str) -> String {
    let mut out = String::with_capacity(token.len());
    let mut capital = true;
    for c in token.chars() {
        if capital {
            out.extend(c.to_uppercase());
        } else {
            out.extend(c.to_lowercase());
        }
        capital = c == '&';
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::categories::ALWAYS_REVIEW_PAYEES;

    const NONE: [&str; 0] = [];

    fn payee(description: &str) -> String {
        normalize(description, None).payee
    }

    fn check_all(cases: &[(&str, &str)]) {
        for (description, expected) in cases {
            assert_eq!(&payee(description), expected, "from {description:?}");
        }
    }

    #[test]
    fn strips_processor_prefixes() {
        check_all(&[
            ("SQ *FAKE CAFE", "Fake Cafe"),
            ("SQ* FAKE CAFE", "Fake Cafe"),
            ("TST* ZZZ BAKERY", "Zzz Bakery"),
            ("PAYPAL *FAKESHOP", "Fakeshop"),
            ("PP*FAKESHOP", "Fakeshop"),
            ("SP * FAKE SOAPS", "Fake Soaps"),
            ("POS DEBIT FAKE BOOKS", "Fake Books"),
            ("DEBIT CARD PURCHASE FAKE BOOKS", "Fake Books"),
            ("CHECKCARD 0102 FAKE BOOKS", "Fake Books"),
            ("PURCHASE AUTHORIZED ON 01/02 FAKE BOOKS", "Fake Books"),
            ("RECURRING PAYMENT FAKE GYM", "Fake Gym"),
            ("sq *tst* fake cafe", "Fake Cafe"),
        ]);
    }

    #[test]
    fn strips_store_numbers_ids_and_digit_runs() {
        check_all(&[
            ("FAKE CAFE #1234", "Fake Cafe"),
            ("FAKE CAFE STORE 12", "Fake Cafe Store"),
            ("FAKE CAFE 0042", "Fake Cafe"),
            ("FAKESHOP 4029357733", "Fakeshop"),
            ("FAKEMART ORDER A1B2C3D4E5", "Fakemart Order"),
            ("FAKEMART*2K4XY7Z9", "Fakemart"),
            ("7 PALMS CAFE #1234", "7 Palms Cafe"),
            ("3M FAKE TOOLS", "3m Fake Tools"),
        ]);
    }

    #[test]
    fn strips_city_and_state() {
        check_all(&[
            ("FAKE CAFE SPRINGFIELD IL", "Fake Cafe"),
            ("SQ *FAKE CAFE #12 SPRINGFIELD IL", "Fake Cafe"),
            (
                "POS DEBIT FAKE HARDWARE STORE 55 RENO NV",
                "Fake Hardware Store",
            ),
            ("FAKE GROCER      SPRINGFIELD IL", "Fake Grocer"),
            ("ZZZMART SPRINGFIELD IL", "Zzzmart"),
            // Fewer than three words: a state code is left as part of the name.
            ("FAKE IL", "Fake Il"),
        ]);
    }

    #[test]
    fn keeps_business_suffixes() {
        check_all(&[
            ("DEMO POWER CO", "Demo Power Co"),
            ("FAKE GAS & ELECTRIC CO", "Fake Gas & Electric Co"),
            ("FAKE WIDGET INC", "Fake Widget Inc"),
            ("DEMO SUPPLY LLC", "Demo Supply Llc"),
            ("FAKE WIDGET CO SPRINGFIELD IL", "Fake Widget Co"),
        ]);
    }

    #[test]
    fn collapses_case_and_punctuation() {
        check_all(&[
            ("fake\t cafe", "Fake Cafe"),
            ("FAKE-CAFE", "Fake Cafe"),
            ("Fake_Cafe, Inc.", "Fake Cafe Inc"),
            ("FAKE CAFE.COM", "Fake Cafe"),
            ("FAKE CAFE.NET/ORDERS", "Fake Cafe Orders"),
            ("  Fake & Sons  ", "Fake & Sons"),
            ("FAKE'S DELI", "Fake's Deli"),
            ("FAKEBAR&GRILL", "Fakebar&Grill"),
        ]);
    }

    #[test]
    fn numbered_checks_become_check() {
        check_all(&[
            ("CHECK #1234", "Check"),
            ("CHECK 0042", "Check"),
            ("Check 77", "Check"),
            ("CHK 12", "Check"),
            ("CHEQUE #9", "Check"),
            ("CHECK", "Check"),
            ("CHECK DEPOSIT", "Check Deposit"),
            ("CHECKERS FAKE DINER", "Checkers Fake Diner"),
        ]);
    }

    #[test]
    fn atm_and_teller_withdrawals_become_cash_withdrawal() {
        check_all(&[
            ("ATM WITHDRAWAL 1234 FAKE ST", "Cash Withdrawal"),
            ("NON-FAKEBANK ATM WDL", "Cash Withdrawal"),
            ("TELLER WITHDRAWAL", "Cash Withdrawal"),
            ("CASH WITHDRAWAL", "Cash Withdrawal"),
            ("FAKEBANK ATM WITHDRAW #55", "Cash Withdrawal"),
            ("ATM FEE", "Atm Fee"),
            ("ATM DEPOSIT", "Atm Deposit"),
            ("WITHDRAWAL TO SAVINGS", "Withdrawal To Savings"),
        ]);
    }

    #[test]
    fn the_listed_merchants_land_on_their_payees() {
        check_all(&[
            ("AMZN MKTP US*2K4XY7Z9", "Amazon"),
            ("AMAZON.COM*1A2B3C4D5", "Amazon"),
            ("Amazon Prime", "Amazon"),
            ("AMZNMKTP US", "Amazon"),
            ("TARGET 00012345", "Target"),
            ("TARGET #1234 SPRINGFIELD IL", "Target"),
            ("WAL-MART #1234", "Walmart"),
            ("WALMART.COM", "Walmart"),
            ("WM SUPERCENTER #12", "Walmart"),
            ("COSTCO WHSE #123", "Costco"),
            ("COSTCO GAS #1", "Costco"),
            ("SAM'S CLUB #8", "Sam's Club"),
            ("SAMS CLUB 1234", "Sam's Club"),
            ("SAMSCLUB", "Sam's Club"),
            ("VENMO PAYMENT 1234", "Venmo"),
            ("VENMO *J DOE", "Venmo"),
            ("EBAY O*12-34567-89012", "eBay"),
            ("TARGETED ADS", "Targeted Ads"),
        ]);
    }

    #[test]
    fn every_built_in_payee_is_a_starter_always_review_payee() {
        let built_in = MERCHANTS
            .iter()
            .map(|(payee, _)| *payee)
            .chain(["Check", "Cash Withdrawal"]);
        for payee in built_in {
            assert!(ALWAYS_REVIEW_PAYEES.contains(&payee), "{payee}");
        }
        assert_eq!(MERCHANTS.len() + 2, ALWAYS_REVIEW_PAYEES.len());
    }

    #[test]
    fn prefers_the_bank_supplied_payee_and_keeps_the_raw_description() {
        let normalized = normalize(
            "  SQ *FAKE CAFE 123 SPRINGFIELD IL ",
            Some("Fake Cafe & Bakery"),
        );
        assert_eq!(normalized.payee, "Fake Cafe & Bakery");
        assert_eq!(normalized.raw, "SQ *FAKE CAFE 123 SPRINGFIELD IL");
    }

    #[test]
    fn the_bank_supplied_payee_is_cleaned_too() {
        assert_eq!(
            normalize("whatever", Some("TST* FAKE CAFE #4")).payee,
            "Fake Cafe"
        );
        assert_eq!(normalize("CHECK #12", Some("Check")).payee, "Check");
        assert_eq!(
            normalize("AMZN MKTP US", Some("Amazon.com")).payee,
            "Amazon"
        );
    }

    #[test]
    fn falls_back_to_the_description_then_to_unknown() {
        let from_description = |bank: Option<&str>| normalize("FAKE CAFE #4", bank).payee;
        assert_eq!(from_description(None), "Fake Cafe");
        assert_eq!(from_description(Some("   ")), "Fake Cafe");
        assert_eq!(from_description(Some("1234")), "Fake Cafe");
        assert_eq!(normalize("#### 1234", None).payee, "Unknown");
        assert_eq!(normalize("  ", Some("")).payee, "Unknown");
    }

    #[test]
    fn look_alikes_share_leading_words() {
        let existing = [
            "Fake Cafe",
            "Fake Cafe Downtown",
            "Fake Hardware",
            "Other Place",
        ];
        // A shared leading word of four letters or more is enough, however the rest reads.
        assert_eq!(
            look_alikes("Fake Cafe Uptown", existing),
            ["Fake Cafe", "Fake Cafe Downtown", "Fake Hardware"]
        );
        // A short leading word counts only when one name's words begin the other's.
        assert_eq!(
            look_alikes("The Deli", ["The Deli Downtown", "The Bar"]),
            ["The Deli Downtown"]
        );
        assert_eq!(look_alikes("Sams Club", ["Sam's Club"]), ["Sam's Club"]);
    }

    #[test]
    fn look_alikes_are_a_letter_or_two_apart() {
        assert_eq!(look_alikes("Fakecafe", ["Fakecafee"]), ["Fakecafee"]);
        assert_eq!(look_alikes("Cafe", ["Cake", "Cook"]), ["Cake"]);
        assert_eq!(look_alikes("Zzzbakery", ["Zzzbakeri"]), ["Zzzbakeri"]);
        // Two apart is too far for a short name but fine for a long one.
        assert_eq!(look_alikes("Cafe", ["Cage Z"]), NONE);
        assert_eq!(look_alikes("Longername", ["Longernxxe"]), ["Longernxxe"]);
        assert_eq!(look_alikes("Longername", ["Longerxxxe"]), NONE);
    }

    #[test]
    fn look_alikes_leave_out_the_same_spelling_and_strangers() {
        assert_eq!(look_alikes("Fake Cafe", ["Fake Cafe"]), NONE);
        assert_eq!(look_alikes("Fake Cafe", ["Zzz Bakery", "Qrs Tools"]), NONE);
        assert_eq!(look_alikes("Fake Cafe", ["", "--"]), NONE);
        assert_eq!(look_alikes("", ["Fake Cafe"]), NONE);
        assert_eq!(look_alikes("Fake Cafe", Vec::<&str>::new()), NONE);
        // Too short for an edit distance to mean anything.
        assert_eq!(look_alikes("Ab", ["Ac"]), NONE);
    }

    #[test]
    fn look_alikes_only_suggest() {
        let existing = ["Fake Cafe".to_owned(), "Fake Cafes".to_owned()];
        let candidates = look_alikes("Fake Cafe Two", existing.iter().map(String::as_str));
        assert_eq!(candidates, ["Fake Cafe", "Fake Cafes"]);
        // The existing list is untouched and the candidate is a borrow of it, not a new payee.
        assert_eq!(existing.len(), 2);
        assert!(std::ptr::eq(candidates[0], existing[0].as_str()));
    }
}
