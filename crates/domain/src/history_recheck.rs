//! The history re-check (docs/spec/m3-categorization-review.md#history-re-check): which of a payee's
//! past rows look like slips, because they disagree with its strong majority.
//!
//! Pure, and only a proposal: a person approves each fix.

/// How many categorized rows a payee needs.
const ROWS: usize = 5;
/// The share of them its top category needs: 7 in 10.
const MAJORITY: (usize, usize) = (7, 10);
/// How many of the newest rows in one other category make a deliberate switch.
const SWITCH: usize = 3;

/// A payee's row with one category. Categories are ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub id: i64,
    pub category: i64,
    /// A person chose to keep it: it still counts, but is never flagged.
    pub kept: bool,
}

/// What the re-check found for a payee: "Usually Gas (47 of 49)", and the rows that aren't.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The category most rows have, proposed for the flagged ones.
    pub usual: i64,
    pub usual_rows: usize,
    /// All the categorized rows.
    pub rows: usize,
    /// The likely slips' ids, oldest first; never empty.
    pub flagged: Vec<i64>,
}

/// Re-checks a payee's categorized rows, oldest first. `None` if it has no strong majority or
/// nothing disagrees with it.
#[must_use]
pub fn recheck(history: &[Row]) -> Option<Found> {
    let rows = history.len();
    if rows < ROWS {
        return None;
    }
    let (num, den) = MAJORITY;
    // Only one category can hold that much, and it's then in the middle once they're sorted.
    let mut categories: Vec<i64> = history.iter().map(|row| row.category).collect();
    categories.sort_unstable();
    let usual = *categories.get(rows / 2)?;
    let usual_rows = history.iter().filter(|row| row.category == usual).count();
    if usual_rows * den < rows * num {
        return None;
    }
    let newest = history.last()?.category;
    let run = history
        .iter()
        .rev()
        .take_while(|row| row.category == newest)
        .count();
    let switched = if run >= SWITCH { run } else { 0 };
    let flagged: Vec<i64> = history
        .iter()
        .take(rows - switched)
        .filter(|row| row.category != usual && !row.kept)
        .map(|row| row.id)
        .collect();
    (!flagged.is_empty()).then_some(Found {
        usual,
        usual_rows,
        rows,
        flagged,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAS: i64 = 10;
    const FOOD: i64 = 20;
    const FUN: i64 = 5;
    const NONE: [i64; 0] = [];

    /// Rows in these categories, oldest first, with ids from 1.
    fn rows(categories: &[(i64, usize)]) -> Vec<Row> {
        let each = categories
            .iter()
            .flat_map(|&(category, times)| std::iter::repeat_n(category, times));
        (1..)
            .zip(each)
            .map(|(id, category)| Row {
                id,
                category,
                kept: false,
            })
            .collect()
    }

    fn flagged(categories: &[(i64, usize)]) -> Vec<i64> {
        recheck(&rows(categories)).map_or_else(Vec::new, |found| found.flagged)
    }

    #[test]
    fn names_the_usual_category_and_flags_the_rest() {
        let found = recheck(&rows(&[(GAS, 20), (FOOD, 1), (GAS, 27), (FUN, 1)]));
        assert_eq!(
            found,
            Some(Found {
                usual: GAS,
                usual_rows: 47,
                rows: 49,
                flagged: vec![21, 49],
            })
        );
    }

    #[test]
    fn a_payee_needs_five_rows() {
        assert_eq!(flagged(&[(FOOD, 1), (GAS, 3)]), NONE);
        assert_eq!(flagged(&[(FOOD, 1), (GAS, 4)]), [1]);
    }

    #[test]
    fn the_top_category_needs_seventy_percent() {
        assert_eq!(flagged(&[(FOOD, 3), (GAS, 7)]), [1, 2, 3]);
        // 69 of 100, then 2 of 3.
        assert_eq!(flagged(&[(FOOD, 31), (GAS, 69)]), NONE);
        assert_eq!(flagged(&[(FOOD, 2), (GAS, 4)]), NONE);
        assert_eq!(flagged(&[(FOOD, 2), (FUN, 2), (GAS, 6)]), NONE);
    }

    #[test]
    fn a_consistent_payee_has_nothing_to_fix() {
        assert_eq!(recheck(&rows(&[(GAS, 9)])), None);
        assert_eq!(recheck(&[]), None);
    }

    #[test]
    fn three_newest_rows_in_one_other_category_are_a_switch() {
        assert_eq!(flagged(&[(GAS, 10), (FOOD, 2)]), [11, 12]);
        assert_eq!(flagged(&[(GAS, 10), (FOOD, 3)]), NONE);
        assert_eq!(flagged(&[(GAS, 10), (FOOD, 4)]), NONE);
    }

    #[test]
    fn only_the_run_itself_is_exempt() {
        // An earlier stray, in the same category or another, is still a slip.
        assert_eq!(flagged(&[(GAS, 5), (FOOD, 1), (GAS, 6), (FOOD, 3)]), [6]);
        assert_eq!(flagged(&[(GAS, 5), (FUN, 1), (GAS, 6), (FOOD, 3)]), [6]);
        // Not the newest, or not one category.
        assert_eq!(flagged(&[(GAS, 9), (FOOD, 3), (GAS, 1)]), [10, 11, 12]);
        assert_eq!(flagged(&[(GAS, 9), (FOOD, 2), (FUN, 1)]), [10, 11, 12]);
    }

    #[test]
    fn a_kept_row_counts_but_is_not_flagged() {
        let mut history = rows(&[(FOOD, 2), (GAS, 8)]);
        history[0].kept = true;
        let found = recheck(&history).unwrap();
        assert_eq!((found.usual_rows, found.rows), (8, 10));
        assert_eq!(found.flagged, [2]);
        history[1].kept = true;
        assert_eq!(recheck(&history), None);
    }

    #[test]
    fn a_kept_row_is_part_of_a_switch() {
        let mut history = rows(&[(GAS, 10), (FOOD, 3)]);
        history[10].kept = true;
        assert_eq!(recheck(&history), None);
    }
}
