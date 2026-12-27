//! Which of Actual's rules become suggestions
//! (docs/spec/m3-categorization-review.md#rule-suggestions): the ones that say "this payee, this
//! amount → that category". Everything else is payee history's to work out.
//!
//! Actual keeps a rule's conditions and actions as JSON, with its internal field names
//! (`description` is the payee). Reading one never fails: a rule that can't be read just doesn't
//! qualify.

use serde_json::Value;

use crate::Money;
use crate::rule_suggestions::NO_LIMIT;
use crate::rules::Condition;

/// A row of Actual's `rules`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawRule {
    /// A JSON array.
    pub conditions: Option<String>,
    /// `and` or `or`; older exports have none, which is `and`.
    pub conditions_op: Option<String>,
    /// A JSON array.
    pub actions: Option<String>,
    pub tombstone: bool,
}

impl RawRule {
    /// Whether Actual counts it as a rule: it ignores one without conditions or actions.
    #[must_use]
    pub fn is_live(&self) -> bool {
        !self.tombstone && self.conditions.is_some() && self.actions.is_some()
    }
}

/// Amounts as stored, both ends included; `from` is at most `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AmountRange {
    pub from: Money,
    pub to: Money,
}

impl AmountRange {
    /// As a rule's condition.
    #[must_use]
    pub fn condition(self) -> Condition {
        if self.from == self.to {
            Condition::AmountIs(self.from)
        } else {
            Condition::AmountBetween(self.from, self.to)
        }
    }
}

/// A rule that qualifies by its shape, with Actual's ids as the rule has them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Qualifying {
    /// Any of these; never empty.
    pub payees: Vec<String>,
    pub amount: AmountRange,
    pub category: String,
}

/// What a live rule says, if it's all of a payee match and an amount condition, and only sets the
/// category.
pub(crate) fn qualifying(rule: &RawRule) -> Option<Qualifying> {
    if !rule.is_live() || rule.conditions_op.as_deref().is_some_and(|op| op != "and") {
        return None;
    }
    let read = |text: &Option<String>| serde_json::from_str::<Vec<Value>>(text.as_deref()?).ok();
    let conditions = read(&rule.conditions)?;
    let [one, other] = conditions.as_slice() else {
        return None;
    };
    let (payees, amount) = payees(one)
        .zip(amount(other))
        .or_else(|| payees(other).zip(amount(one)))?;
    let actions = read(&rule.actions)?;
    let [action] = actions.as_slice() else {
        return None;
    };
    Some(Qualifying {
        payees,
        amount,
        category: category(action)?,
    })
}

fn text<'a>(part: &'a Value, key: &str) -> Option<&'a str> {
    part.get(key)?.as_str()
}

/// The payees a condition asks for: `is` one, or `oneOf` some.
fn payees(condition: &Value) -> Option<Vec<String>> {
    if !matches!(text(condition, "field")?, "description" | "payee") {
        return None;
    }
    let value = condition.get("value")?;
    let ids: Vec<String> = match text(condition, "op")? {
        "is" => vec![value.as_str()?.to_owned()],
        "oneOf" => value
            .as_array()?
            .iter()
            .map(|id| id.as_str().map(str::to_owned))
            .collect::<Option<_>>()?,
        _ => return None,
    };
    (!ids.is_empty()).then_some(ids)
}

/// The amounts a condition asks for, as Actual would match them. The app has no open-ended
/// amounts, so "more than" ends at [`NO_LIMIT`] *(agent)*.
fn amount(condition: &Value) -> Option<AmountRange> {
    if text(condition, "field")? != "amount" {
        return None;
    }
    let value = condition.get("value")?;
    let cents = |value: &Value| {
        value
            .as_i64()
            .filter(|v| (-NO_LIMIT..=NO_LIMIT).contains(v))
    };
    let op = text(condition, "op")?;
    let (low, high) = if op == "isbetween" {
        let (a, b) = (cents(value.get("num1")?)?, cents(value.get("num2")?)?);
        (a.min(b), a.max(b))
    } else {
        let amount = cents(value)?;
        match op {
            "is" => (amount, amount),
            "isapprox" => {
                // Actual's own: 7.5% either way, rounded to a cent.
                let give = (amount.abs() * 75 + 500) / 1000;
                (amount - give, amount + give)
            }
            "gt" => (amount + 1, NO_LIMIT),
            "gte" => (amount, NO_LIMIT),
            "lt" => (-NO_LIMIT, amount - 1),
            "lte" => (-NO_LIMIT, amount),
            _ => return None,
        }
    };
    // "Outflow" and "inflow" compare the amount without its sign, one way only.
    let option = |name: &str| {
        let options = condition.get("options");
        options.and_then(|o| o.get(name)?.as_bool()) == Some(true)
    };
    let (low, high) = match (option("outflow"), option("inflow")) {
        (true, _) => (-high, -low.max(0)),
        (false, true) => (low.max(0), high),
        (false, false) => (low, high),
    };
    (low <= high).then_some(AmountRange {
        from: Money::from_minor(low),
        to: Money::from_minor(high),
    })
}

/// The category a plain "set category" sets. One worked out by a template or a formula, or set on
/// a split's line, isn't plain.
fn category(action: &Value) -> Option<String> {
    let plain = match action.get("options") {
        None | Some(Value::Null) => true,
        Some(Value::Object(options)) => options
            .iter()
            .all(|(name, value)| value.is_null() || (name == "splitIndex" && *value == 0)),
        Some(_) => false,
    };
    let sets_category =
        text(action, "op")? == "set" && text(action, "field")? == "category" && plain;
    let id = text(action, "value")?;
    sets_category.then(|| id.to_owned())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn payee() -> Value {
        json!({ "op": "is", "field": "description", "value": "p1", "type": "id" })
    }

    fn costs(op: &str, value: &Value) -> Value {
        json!({ "op": op, "field": "amount", "value": value, "type": "number" })
    }

    fn sets() -> Value {
        json!({ "op": "set", "field": "category", "value": "c1", "type": "id" })
    }

    fn rule(conditions: &Value, actions: &Value) -> RawRule {
        RawRule {
            conditions: Some(conditions.to_string()),
            conditions_op: Some("and".to_owned()),
            actions: Some(actions.to_string()),
            tombstone: false,
        }
    }

    fn usual() -> RawRule {
        rule(
            &json!([payee(), costs("is", &json!(-500))]),
            &json!([sets()]),
        )
    }

    fn range(from: i64, to: i64) -> AmountRange {
        AmountRange {
            from: Money::from_minor(from),
            to: Money::from_minor(to),
        }
    }

    #[test]
    fn a_payee_and_an_amount_that_set_a_category_qualify() {
        let found = Qualifying {
            payees: vec!["p1".to_owned()],
            amount: range(-500, -500),
            category: "c1".to_owned(),
        };
        assert_eq!(qualifying(&usual()), Some(found.clone()));
        let amount = costs("is", &json!(-500));
        let other_way = rule(&json!([amount, payee()]), &json!([sets()]));
        assert_eq!(qualifying(&other_way), Some(found.clone()));
        let older = RawRule {
            conditions_op: None,
            ..usual()
        };
        assert_eq!(qualifying(&older), Some(found.clone()));
        let mut whole = sets();
        whole["options"] = json!({ "splitIndex": 0, "template": null });
        let whole = rule(&json!([payee(), amount]), &json!([whole]));
        assert_eq!(qualifying(&whole), Some(found));

        let some = json!({ "op": "oneOf", "field": "payee", "value": ["p1", "p2"] });
        let some = rule(&json!([some, amount]), &json!([sets()]));
        assert_eq!(qualifying(&some).unwrap().payees, ["p1", "p2"]);
    }

    #[test]
    fn other_conditions_do_not() {
        let amount = || costs("is", &json!(-500));
        let notes = || json!({ "op": "contains", "field": "notes", "value": "gift" });
        let bank_text = json!({ "op": "contains", "field": "imported_description", "value": "x" });
        let who =
            |op: &str, value: Value| json!({ "op": op, "field": "description", "value": value });
        for (case, conditions) in [
            ("payee only", json!([payee()])),
            ("amount only", json!([amount()])),
            ("none", json!([])),
            ("two payees", json!([payee(), payee()])),
            ("two amounts", json!([amount(), amount()])),
            ("notes", json!([payee(), notes()])),
            ("notes too", json!([payee(), amount(), notes()])),
            ("bank text", json!([bank_text, amount()])),
            ("not a payee", json!([who("isNot", json!("p1")), amount()])),
            ("no payee", json!([who("is", Value::Null), amount()])),
            ("one of none", json!([who("oneOf", json!([])), amount()])),
            (
                "one of nothing",
                json!([who("oneOf", json!([null])), amount()]),
            ),
            ("not a list", json!({})),
            ("not conditions", json!([1, 2])),
        ] {
            let found = qualifying(&rule(&conditions, &json!([sets()])));
            assert_eq!(found, None, "{case}");
        }
    }

    #[test]
    fn other_actions_do_not() {
        let with = |key: &str, value: Value| {
            let mut action = sets();
            action[key] = value;
            json!([action])
        };
        for (case, actions) in [
            ("none", json!([])),
            (
                "adds a note",
                json!([sets(), { "op": "append-notes", "value": "hi" }]),
            ),
            ("sets the notes", with("field", json!("notes"))),
            (
                "a schedule",
                json!([{ "op": "link-schedule", "value": "s" }]),
            ),
            ("clears the category", with("value", Value::Null)),
            (
                "a template",
                with("options", json!({ "template": "{{ x }}" })),
            ),
            (
                "a split's line",
                with("options", json!({ "splitIndex": 1 })),
            ),
            ("odd options", with("options", json!("x"))),
        ] {
            let conditions = json!([payee(), costs("is", &json!(-500))]);
            assert_eq!(qualifying(&rule(&conditions, &actions)), None, "{case}");
        }
    }

    #[test]
    fn any_of_the_conditions_a_deleted_rule_and_an_unreadable_one_do_not() {
        let some = |text: &str| Some(text.to_owned());
        for (case, rule) in [
            (
                "any of",
                RawRule {
                    conditions_op: some("or"),
                    ..usual()
                },
            ),
            (
                "deleted",
                RawRule {
                    tombstone: true,
                    ..usual()
                },
            ),
            (
                "without conditions",
                RawRule {
                    conditions: None,
                    ..usual()
                },
            ),
            (
                "without actions",
                RawRule {
                    actions: None,
                    ..usual()
                },
            ),
            (
                "unreadable",
                RawRule {
                    conditions: some("[{"),
                    ..usual()
                },
            ),
        ] {
            assert_eq!(qualifying(&rule), None, "{case}");
        }
    }

    #[test]
    fn amounts_become_ranges_as_actual_matches_them() {
        let (out, into) = (json!({ "outflow": true }), json!({ "inflow": true }));
        let between = |a: i64, b: i64| json!({ "num1": a, "num2": b });
        for (op, value, options, expected) in [
            ("is", json!(-500), Value::Null, Some((-500, -500))),
            ("is", json!(500), out.clone(), Some((-500, -500))),
            ("is", json!(500), into.clone(), Some((500, 500))),
            ("is", json!(-500), out.clone(), None),
            ("isapprox", json!(-1000), Value::Null, Some((-1075, -925))),
            ("isapprox", json!(1000), out.clone(), Some((-1075, -925))),
            // 7.5% of 5.10 is 38.25 cents, of 5.40 is 40.5.
            ("isapprox", json!(510), into.clone(), Some((472, 548))),
            ("isapprox", json!(540), into.clone(), Some((499, 581))),
            (
                "isbetween",
                between(3000, 1000),
                out.clone(),
                Some((-3000, -1000)),
            ),
            (
                "isbetween",
                between(-3000, 1000),
                Value::Null,
                Some((-3000, 1000)),
            ),
            (
                "isbetween",
                between(-3000, 1000),
                into.clone(),
                Some((0, 1000)),
            ),
            ("isbetween", between(-3000, -1000), out.clone(), None),
            ("lt", json!(2000), out.clone(), Some((-1999, 0))),
            ("lte", json!(2000), into.clone(), Some((0, 2000))),
            ("gt", json!(2000), out.clone(), Some((-NO_LIMIT, -2001))),
            ("gte", json!(2000), into, Some((2000, NO_LIMIT))),
            ("lt", json!(-2000), Value::Null, Some((-NO_LIMIT, -2001))),
            ("gt", json!(-2000), Value::Null, Some((-1999, NO_LIMIT))),
            ("gt", json!(NO_LIMIT), Value::Null, None),
            ("is", json!(NO_LIMIT + 1), Value::Null, None),
            ("is", json!(5.5), Value::Null, None),
            ("is", between(1, 2), Value::Null, None),
            ("isbetween", json!(500), Value::Null, None),
            ("isNot", json!(500), Value::Null, None),
        ] {
            let mut condition = costs(op, &value);
            condition["options"] = options.clone();
            let expected = expected.map(|(from, to)| range(from, to));
            assert_eq!(amount(&condition), expected, "{op} {value} {options}");
        }
    }

    #[test]
    fn one_amount_is_exact_and_more_are_a_range() {
        let shown = |from, to| format!("{:?}", range(from, to).condition());
        assert_eq!(shown(-500, -500), "AmountIs(Money(-500))");
        assert_eq!(shown(-500, -1), "AmountBetween(Money(-500), Money(-1))");
    }
}
