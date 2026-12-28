//! Pure logic: money, dates and the rules on them.
//!
//! No axum, no sqlx, no tokio, no I/O: `scripts/layering.py` fails the check if any of them
//! reaches this crate's dependency tree.

pub mod accounts;
pub mod accuracy;
pub mod actual;
pub mod actual_overlap;
pub mod actual_rules;
pub mod balances;
pub mod budgets;
pub mod categories;
pub mod classifier;
pub mod csv_import;
mod currency;
mod date;
pub mod feed;
pub mod history_recheck;
pub mod history_vote;
pub mod import;
pub mod login;
pub mod manual;
pub mod matching;
mod money;
mod month;
pub mod ofx;
pub mod payees;
pub mod profile;
pub mod retrain_schedule;
pub mod rule_suggestions;
pub mod rules;
mod setup_code;
pub mod sync_health;
pub mod sync_schedule;
pub mod throttle;
mod timezone;
pub mod transactions;
pub mod transfers;

pub use currency::{CURRENCIES, Currency, UnknownCurrency};
pub use date::{Date, DateError};
pub use money::Money;
pub use month::{MonthError, YearMonth};
pub use setup_code::SetupCode;
pub use timezone::{TimeZone, UnknownTimeZone};
