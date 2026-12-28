use super::*;

fn month(s: &str) -> YearMonth {
    s.parse().unwrap()
}

fn date(s: &str) -> Date {
    s.parse().unwrap()
}

fn money(minor: i64) -> Money {
    Money::from_minor(minor)
}

fn months(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).unwrap()
}

fn repeating(anchor: &str, period: u32) -> Schedule {
    Schedule {
        anchor: month(anchor),
        period_months: months(period),
        repeats: true,
    }
}

fn window(first: &str, last: &str) -> Window {
    Window {
        first: month(first),
        last: month(last),
    }
}

/// Day `passed` of a 100-day window, so days read as percentage points.
fn day(passed: u32) -> Elapsed {
    Elapsed {
        passed_days: passed,
        total_days: 100,
    }
}

#[test]
fn monthly_windows_are_single_months() {
    let monthly = repeating("2027-01", 1);
    assert_eq!(
        monthly.window(month("2027-01")),
        Some(window("2027-01", "2027-01"))
    );
    assert_eq!(
        monthly.window(month("2028-07")),
        Some(window("2028-07", "2028-07"))
    );
}

#[test]
fn three_month_windows_from_february() {
    let quarterly = repeating("2027-02", 3);
    for m in ["2027-02", "2027-03", "2027-04"] {
        assert_eq!(
            quarterly.window(month(m)),
            Some(window("2027-02", "2027-04")),
            "{m}"
        );
    }
    assert_eq!(
        quarterly.window(month("2027-05")),
        Some(window("2027-05", "2027-07"))
    );
    assert_eq!(
        quarterly.window(month("2028-01")),
        Some(window("2027-11", "2028-01"))
    );
}

#[test]
fn six_month_windows_cross_the_year_end() {
    let half_yearly = repeating("2027-09", 6);
    for m in ["2027-09", "2027-12", "2028-01", "2028-02"] {
        assert_eq!(
            half_yearly.window(month(m)),
            Some(window("2027-09", "2028-02")),
            "{m}"
        );
    }
    assert_eq!(
        half_yearly.window(month("2028-03")),
        Some(window("2028-03", "2028-08"))
    );
}

#[test]
fn a_one_time_budget_has_one_window() {
    let once = Schedule {
        repeats: false,
        ..repeating("2027-02", 3)
    };
    assert_eq!(
        once.window(month("2027-02")),
        Some(window("2027-02", "2027-04"))
    );
    assert_eq!(
        once.window(month("2027-04")),
        Some(window("2027-02", "2027-04"))
    );
    assert_eq!(once.window(month("2027-05")), None);
    assert_eq!(once.window(month("2028-02")), None);
}

#[test]
fn there_is_no_window_before_the_anchor_month() {
    let quarterly = repeating("2027-02", 3);
    assert_eq!(quarterly.window(month("2027-01")), None);
    assert_eq!(quarterly.window(month("2026-02")), None);
}

#[test]
fn there_is_no_window_past_the_end_of_the_calendar() {
    assert_eq!(repeating("9999-11", 3).window(month("9999-12")), None);
}

#[test]
fn an_archived_budget_keeps_the_window_under_way_and_no_later_one() {
    let quarterly = repeating("2027-02", 3);
    let archived = Some(month("2027-06"));
    let at = |m| quarterly.window_until(month(m), archived);
    assert_eq!(at("2027-04"), Some(window("2027-02", "2027-04")));
    // June's window started in May and stays whole.
    assert_eq!(at("2027-07"), Some(window("2027-05", "2027-07")));
    assert_eq!(at("2027-08"), None);
    assert_eq!(
        quarterly.window_until(month("2027-08"), None),
        quarterly.window(month("2027-08"))
    );
    // Archived before it started: no window at all.
    assert_eq!(
        quarterly.window_until(month("2027-02"), Some(month("2027-01"))),
        None
    );
}

#[test]
fn schedules_overlap_when_they_share_a_month() {
    let once = |anchor, period| Schedule {
        repeats: false,
        ..repeating(anchor, period)
    };
    let both_ways = |a: Schedule, b: Schedule| {
        assert_eq!(a.overlaps(b), b.overlaps(a));
        a.overlaps(b)
    };
    assert!(both_ways(repeating("2027-01", 1), repeating("2030-05", 3)));
    // A one-time budget ending the month before a repeating one starts.
    assert!(!both_ways(once("2027-01", 3), repeating("2027-04", 1)));
    assert!(both_ways(once("2027-01", 3), repeating("2027-03", 1)));
    assert!(!both_ways(once("2027-01", 2), once("2027-03", 2)));
    assert!(both_ways(once("2027-01", 3), once("2027-03", 2)));
    // A one-time budget inside a repeating one's windows.
    assert!(both_ways(once("2028-01", 1), repeating("2027-01", 1)));
}

#[test]
fn an_override_changes_only_its_own_window() {
    let targets = [(month("2027-01"), money(400))];
    let overrides = [(month("2027-12"), money(600))];
    let target = |m| target_for(month(m), &targets, &overrides);
    assert_eq!(target("2027-11"), Some(money(400)));
    assert_eq!(target("2027-12"), Some(money(600)));
    assert_eq!(target("2028-01"), Some(money(400)));
}

#[test]
fn a_target_change_applies_from_its_window_forward() {
    // Newest first: order doesn't matter.
    let targets = [
        (month("2027-05"), money(500)),
        (month("2027-02"), money(300)),
    ];
    let target = |m| target_for(month(m), &targets, &[]);
    assert_eq!(target("2027-02"), Some(money(300)));
    assert_eq!(target("2027-04"), Some(money(300)));
    assert_eq!(target("2027-05"), Some(money(500)));
    assert_eq!(target("2028-05"), Some(money(500)));
    assert_eq!(target("2027-01"), None);
}

#[test]
fn elapsed_on_the_first_and_last_days_of_a_window() {
    let quarter = repeating("2027-02", 3).window(month("2027-03")).unwrap();
    let elapsed = |d| quarter.elapsed(date(d));
    let of_89 = |passed_days| Elapsed {
        passed_days,
        total_days: 89,
    };
    assert_eq!(elapsed("2027-01-31"), of_89(0));
    assert_eq!(elapsed("2027-02-01"), of_89(1));
    assert_eq!(elapsed("2027-04-30"), of_89(89));
    assert_eq!(elapsed("2027-05-01"), of_89(89));
    assert_eq!(elapsed("2028-01-01"), of_89(89));
    assert!(elapsed("2027-01-01").share().abs() < f64::EPSILON);
    assert!((elapsed("2027-04-30").share() - 1.0).abs() < f64::EPSILON);
}

#[test]
fn elapsed_in_a_leap_february() {
    let february = repeating("2028-02", 1).window(month("2028-02")).unwrap();
    let elapsed = |d| february.elapsed(date(d));
    let of_29 = |passed_days| Elapsed {
        passed_days,
        total_days: 29,
    };
    assert_eq!(elapsed("2028-02-01"), of_29(1));
    assert_eq!(elapsed("2028-02-28"), of_29(28));
    assert_eq!(elapsed("2028-02-29"), of_29(29));
    assert_eq!(elapsed("2028-03-01"), of_29(29));
}

#[test]
fn over_is_more_than_the_target() {
    let target = money(20_000);
    assert_eq!(status(money(20_000), target, day(100)), Status::OnTrack);
    assert_eq!(status(money(20_001), target, day(100)), Status::Over);
    assert_eq!(bar_color(money(20_000), target), BarColor::NearLimit);
    assert_eq!(bar_color(money(20_001), target), BarColor::Over);
}

#[test]
fn ahead_of_pace_is_more_than_ten_points_ahead() {
    let target = money(20_000);
    assert_eq!(status(money(12_000), target, day(50)), Status::OnTrack);
    assert_eq!(status(money(12_001), target, day(50)), Status::AheadOfPace);
    // Spent in full with 90% of the window gone is exactly ten points ahead.
    assert_eq!(status(target, target, day(90)), Status::OnTrack);
    assert_eq!(status(target, target, day(89)), Status::AheadOfPace);
    // Before the window starts.
    assert_eq!(status(money(2_000), target, day(0)), Status::OnTrack);
    assert_eq!(status(money(2_001), target, day(0)), Status::AheadOfPace);
}

#[test]
fn ten_points_is_exact_when_the_shares_do_not_divide_evenly() {
    // 1 of 3 days is 33 1/3 points; ten more is 13 of 30.
    let third = Elapsed {
        passed_days: 1,
        total_days: 3,
    };
    assert_eq!(status(money(13), money(30), third), Status::OnTrack);
    assert_eq!(status(money(14), money(30), third), Status::AheadOfPace);
}

#[test]
fn the_bar_is_near_its_limit_from_ninety_percent() {
    let target = money(1_000);
    assert_eq!(bar_color(money(899), target), BarColor::Accent);
    assert_eq!(bar_color(money(900), target), BarColor::NearLimit);
    // Color and status are separate: near the limit, yet on track.
    assert_eq!(status(money(900), target, day(95)), Status::OnTrack);
}

#[test]
fn a_zero_target_is_over_once_anything_is_spent() {
    assert_eq!(status(money(0), Money::ZERO, day(0)), Status::OnTrack);
    assert_eq!(bar_color(money(0), Money::ZERO), BarColor::Accent);
    assert_eq!(status(money(1), Money::ZERO, day(100)), Status::Over);
    assert_eq!(bar_color(money(1), Money::ZERO), BarColor::Over);
}

#[test]
fn refunds_can_take_spending_below_zero() {
    for target in [money(0), money(1_000)] {
        assert_eq!(status(money(-500), target, day(0)), Status::OnTrack);
        assert_eq!(bar_color(money(-500), target), BarColor::Accent);
    }
}

#[test]
fn the_largest_amounts_do_not_overflow() {
    let max = money(i64::MAX);
    let long = Elapsed {
        passed_days: 0,
        total_days: u32::MAX,
    };
    assert_eq!(status(max, max, long), Status::AheadOfPace);
    assert_eq!(bar_color(max, max), BarColor::NearLimit);
}

fn limit(period: u32, target: i64) -> Limit {
    Limit {
        period_months: months(period),
        target: money(target),
    }
}

#[test]
fn warns_when_monthly_categories_add_up_to_more_than_the_group() {
    let group = limit(1, 1_000);
    assert_eq!(cap_warning(group, &[limit(1, 600), limit(1, 400)]), None);
    assert_eq!(
        cap_warning(group, &[limit(1, 600), limit(1, 401)]),
        Some(money(1_001))
    );
    assert_eq!(cap_warning(group, &[]), None);
}

#[test]
fn the_cap_warning_leaves_out_multi_month_budgets() {
    assert_eq!(
        cap_warning(limit(1, 1_000), &[limit(1, 600), limit(3, 9_000)]),
        None
    );
    assert_eq!(cap_warning(limit(3, 1_000), &[limit(1, 9_000)]), None);
}

#[test]
fn the_cap_total_saturates_instead_of_wrapping() {
    assert_eq!(
        cap_warning(limit(1, 0), &[limit(1, i64::MAX), limit(1, 1)]),
        Some(money(i64::MAX))
    );
}
