//! When the classifier retrains (docs/spec/m3-categorization-review.md#6-classifier-suggestions-only):
//! once a night, and once a Review session is over. Pure: the time is an argument, so tests move a
//! fake clock.

use jiff::civil::Time;
use jiff::{SignedDuration, Timestamp};

use crate::sync_schedule::SyncTime;

/// When the nightly retrain runs, in the household timezone *(agent)*.
pub const NIGHTLY: SyncTime = SyncTime(Time::constant(3, 30, 0, 0));
/// A Review session is over once nobody has decided anything in Review for this long *(agent)*.
pub const SESSION_OVER_AFTER: SignedDuration = SignedDuration::from_mins(15);
/// How long after startup a missed nightly retrain runs *(agent)*.
pub const CATCH_UP_DELAY: SignedDuration = SignedDuration::from_mins(3);

/// Why a retrain runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Nightly,
    Review,
}

/// What a retrain due now follows.
#[derive(Debug, Clone, Copy)]
pub struct Situation {
    /// The latest nightly time at or before now: [`NIGHTLY`]'s `slot_at_or_before`.
    pub slot: Timestamp,
    /// When the app started.
    pub app_started: Timestamp,
    /// When the last retrain that counts started, whatever its trigger. A failed one counts: it
    /// isn't tried again until the next night or session. One the app stopped in the middle of
    /// doesn't, the first time.
    pub last_run: Option<Timestamp>,
    /// When someone last decided a transaction in Review.
    pub last_decision: Option<Timestamp>,
}

/// The retrain to run at `now`, if one is due.
#[must_use]
pub fn due(situation: Situation, now: Timestamp) -> Option<Trigger> {
    let Situation {
        slot,
        app_started,
        last_run,
        last_decision,
    } = situation;
    let not_since = |at: Timestamp| last_run.is_none_or(|last| last < at);
    let missed = slot < app_started;
    if not_since(slot) && (!missed || now >= app_started + CATCH_UP_DELAY) {
        return Some(Trigger::Nightly);
    }
    last_decision
        .is_some_and(|at| not_since(at) && now >= at + SESSION_OVER_AFTER)
        .then_some(Trigger::Review)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn mins(n: i64) -> SignedDuration {
        SignedDuration::from_mins(n)
    }

    #[test]
    fn nightly_runs_once_a_night() {
        let slot = at("2026-10-28T03:30:00Z");
        let running = Situation {
            slot,
            app_started: slot - mins(600),
            last_run: Some(slot - mins(60 * 24)),
            last_decision: None,
        };
        assert_eq!(due(running, slot), Some(Trigger::Nightly));
        // Late, for a machine that slept through it.
        assert_eq!(due(running, slot + mins(300)), Some(Trigger::Nightly));
        let ran = Situation {
            last_run: Some(slot),
            ..running
        };
        assert_eq!(due(ran, slot + mins(1)), None);
    }

    #[test]
    fn a_missed_night_waits_a_few_minutes_after_the_start() {
        let slot = at("2026-10-28T03:30:00Z");
        let app_started = slot + mins(120);
        let missed = Situation {
            slot,
            app_started,
            last_run: None,
            last_decision: None,
        };
        assert_eq!(due(missed, app_started + mins(2)), None);
        assert_eq!(due(missed, app_started + mins(3)), Some(Trigger::Nightly));
    }

    #[test]
    fn a_review_session_ends_after_a_quiet_quarter_hour() {
        let slot = at("2026-10-28T03:30:00Z");
        let decided = slot + mins(600);
        let reviewed = Situation {
            slot,
            app_started: slot - mins(1),
            last_run: Some(slot),
            last_decision: Some(decided),
        };
        assert_eq!(due(reviewed, decided + mins(14)), None);
        assert_eq!(due(reviewed, decided + mins(15)), Some(Trigger::Review));
        let learned = Situation {
            last_run: Some(decided + mins(15)),
            ..reviewed
        };
        assert_eq!(due(learned, decided + mins(16)), None);
    }
}
