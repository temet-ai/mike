use super::*;

fn number(text: &str, name: &str) -> f64 {
    features(text)
        .get(name)
        .and_then(Value::as_f64)
        .unwrap_or(f64::NAN)
}

#[test]
fn features_tell_an_instruction_from_a_report() {
    let rule = "When a deploy fails, never retry it by hand: run `scripts/deploy --check`.";
    let report = "Deployed abc1234f on 2026-11-02 and the tests passed; it was fixed.";
    assert_eq!(number(rule, "opens_with_a_condition"), 1.0);
    assert_eq!(number(rule, "code"), 1.0);
    assert_eq!(number(report, "dates"), 1.0);
    assert_eq!(number(report, "hashes"), 1.0);
    assert!(number(report, "past_words") > number(rule, "past_words"));
    assert!(number(rule, "orders") > number(report, "orders"));
}

#[test]
fn features_count_who_the_text_speaks_of() {
    assert_eq!(
        number("Tell the user in his local time.", "person_words"),
        2.0
    );
    assert_eq!(number("A fleet seat ends its brief.", "program_words"), 3.0);
}

#[test]
fn features_of_an_empty_text_are_finite() {
    assert!(
        features("")
            .values()
            .all(|value| value.as_f64().is_some_and(f64::is_finite))
    );
}
