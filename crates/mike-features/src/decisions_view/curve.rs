use serde::Serialize;
use serde_json::Value;

const STANDING_FOR_THE_POINT: &str = "/calibration/on_cases_that_stand_for_the_point/cases";
const HARD_OR_PARTIAL: &str = "/calibration/on_hard_or_partial_cases/cases";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Step {
    pub percent: i64,
    pub cases: i64,
    pub groups: i64,
    pub right: Option<i64>,
    pub tested: Option<i64>,
    pub tested_groups: Option<i64>,
    pub tested_whole: Option<i64>,
    pub right_if_same: Option<i64>,
    pub best_fixed: Option<i64>,
    pub log_loss: Option<f64>,
    pub why: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TestedOn {
    pub whole: i64,
    pub part: i64,
}

fn commonest_of_the_test(counts: &Value, tested: i64) -> Option<i64> {
    let answers = counts.pointer("/test/by_answer")?.as_object()?;
    let found: Vec<i64> = answers.values().filter_map(Value::as_i64).collect();
    (found.iter().sum::<i64>() == tested).then(|| found.into_iter().max())?
}

fn best_fixed(found: &Value, counts: &Value, is_yes_or_no: bool) -> Option<i64> {
    let count = |key: &str| found.get(key).and_then(Value::as_i64);
    let (same, tested) = (
        count("test_right_if_always_the_same")?,
        count("test_cases")?,
    );
    count("test_right_by_the_best_fixed_answer")
        .or_else(|| commonest_of_the_test(counts, tested))
        .or_else(|| is_yes_or_no.then(|| same.max(tested - same)))
}

fn step(found: &Value, counts: &Value, is_yes_or_no: bool) -> Option<Step> {
    let count = |key: &str| found.get(key).and_then(Value::as_i64);
    let measured = found.get("measured").and_then(Value::as_bool) == Some(true);
    let of_test = |key: &str| count(key).filter(|_| measured);
    let why = found.get("why").and_then(Value::as_str);
    Some(Step {
        percent: count("percent")?,
        cases: count("cases")?,
        groups: count("groups")?,
        right: of_test("test_right"),
        tested: of_test("test_cases"),
        tested_groups: of_test("test_groups"),
        tested_whole: of_test("test_whole_cases"),
        right_if_same: of_test("test_right_if_always_the_same"),
        best_fixed: best_fixed(found, counts, is_yes_or_no).filter(|_| measured),
        log_loss: found
            .get("test_log_loss")
            .and_then(Value::as_f64)
            .filter(|_| measured),
        why: why.filter(|_| !measured).map(str::to_owned),
    })
}

pub fn steps(metrics: &Value, counts: &Value, is_yes_or_no: bool) -> Vec<Step> {
    let curve = metrics.get("learning_curve").and_then(Value::as_array);
    let mut steps: Vec<Step> = curve
        .into_iter()
        .flatten()
        .filter_map(|found| step(found, counts, is_yes_or_no))
        .collect();
    steps.sort_by_key(|step| step.percent);
    steps
}

fn by_the_curve(step: &Step) -> Option<TestedOn> {
    let (tested, whole) = (step.tested?, step.tested_whole?);
    Some(TestedOn {
        whole,
        part: (tested - whole).max(0),
    })
}

pub fn tested_on(metrics: &Value) -> Option<TestedOn> {
    let cases = |path: &str| metrics.pointer(path).and_then(Value::as_i64).unwrap_or(0);
    let on = TestedOn {
        whole: cases(STANDING_FOR_THE_POINT),
        part: cases(HARD_OR_PARTIAL),
    };
    if on.whole + on.part > 0 {
        return Some(on);
    }
    let curve = steps(metrics, &Value::Null, false);
    curve.iter().rev().find_map(by_the_curve)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn each_step_carries_its_cases_and_its_result_on_the_same_test() {
        let metrics = json!({"learning_curve": [
            {"measured": true, "percent": 100, "groups": 40, "cases": 160, "test_log_loss": 0.41, "test_right": 44, "test_cases": 50},
            {"measured": false, "percent": 25, "groups": 10, "cases": 12, "why": "nothing can be learned from so few cases"},
            {"measured": true, "percent": 50, "groups": 20, "cases": 81, "test_log_loss": 0.62, "test_right": 37, "test_cases": 50},
        ]});
        let found = steps(&metrics, &Value::Null, false);
        let shown: Vec<_> = found
            .iter()
            .map(|s| (s.percent, s.cases, s.right, s.tested, s.log_loss))
            .collect();
        assert_eq!(
            shown,
            vec![
                (25, 12, None, None, None),
                (50, 81, Some(37), Some(50), Some(0.62)),
                (100, 160, Some(44), Some(50), Some(0.41)),
            ]
        );
        assert_eq!(
            found[0].why.as_deref(),
            Some("nothing can be learned from so few cases")
        );
        assert!(found[2].why.is_none());
    }

    #[test]
    fn the_bar_is_what_the_best_fixed_answer_gets_on_the_test() {
        let curve = |extra: Value| {
            let mut only = json!({"measured": true, "percent": 100, "groups": 9, "cases": 35,
                "test_right": 12, "test_cases": 24});
            for (key, value) in extra.as_object().into_iter().flatten() {
                only[key] = value.clone();
            }
            json!({"learning_curve": [only]})
        };
        let bar = |extra: Value, counts: Value, is_yes_or_no: bool| {
            steps(&curve(extra), &counts, is_yes_or_no)[0].best_fixed
        };
        let same = json!({"test_right_if_always_the_same": 8});
        assert_eq!(bar(same.clone(), Value::Null, true), Some(16));
        let by_answer = |counts: Value| json!({"test": {"by_answer": counts}});
        let three = by_answer(json!({"a": 8, "b": 11, "c": 5}));
        assert_eq!(bar(same.clone(), three, false), Some(11));
        let of_another_test = by_answer(json!({"a": 80, "b": 11}));
        assert_eq!(bar(same.clone(), of_another_test, false), None);
        let sent = json!({"test_right_if_always_the_same": 8,
            "test_right_by_the_best_fixed_answer": 13});
        assert_eq!(bar(sent, Value::Null, true), Some(13));
        assert_eq!(bar(json!({}), Value::Null, true), None);
    }

    #[test]
    fn a_fit_without_a_curve_shows_none() {
        for metrics in [json!({}), Value::Null, json!({"train": {"rows": 900}})] {
            assert!(steps(&metrics, &Value::Null, false).is_empty());
            assert_eq!(tested_on(&metrics), None);
        }
    }

    #[test]
    fn hard_cases_are_never_counted_with_those_that_stand_for_the_point() {
        let on = |whole: Value, part: Value| {
            tested_on(&json!({"calibration": {
                "on_cases_that_stand_for_the_point": whole, "on_hard_or_partial_cases": part
            }}))
        };
        let (some, none) = (
            |cases: i64| json!({"measured": true, "cases": cases}),
            json!({"measured": false, "why": "no such test case"}),
        );
        assert_eq!(
            on(some(40), none.clone()),
            Some(TestedOn { whole: 40, part: 0 })
        );
        assert_eq!(
            on(some(40), some(12)),
            Some(TestedOn {
                whole: 40,
                part: 12
            })
        );
        assert_eq!(on(none, some(9)), Some(TestedOn { whole: 0, part: 9 }));
    }

    #[test]
    fn a_trial_before_there_are_enough_cases_says_what_it_was_tested_on() {
        let trial = json!({"learning_curve": [
            {"measured": true, "percent": 100, "groups": 6, "cases": 24, "test_log_loss": 0.6,
             "test_right": 7, "test_cases": 11, "test_groups": 4, "test_whole_cases": 0,
             "test_right_if_always_the_same": 8},
        ]});
        assert_eq!(tested_on(&trial), Some(TestedOn { whole: 0, part: 11 }));
        let only = &steps(&trial, &Value::Null, false)[0];
        assert_eq!((only.tested_groups, only.right_if_same), (Some(4), Some(8)));
    }
}
