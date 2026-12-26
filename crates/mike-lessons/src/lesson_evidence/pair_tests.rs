use super::*;

fn number(found: &Map<String, Value>, name: &str) -> f64 {
    found.get(name).and_then(Value::as_f64).unwrap_or(f64::NAN)
}

#[test]
fn features_of_a_shortened_restatement_show_what_it_dropped() {
    let found = features(&PairText {
        newer: "Run the tests with `scripts/cx`.",
        older: "Run the tests with `scripts/cx` and --no-fail-fast.",
    });
    assert_eq!(number(&found, "details_only_newer"), 0.0);
    assert_eq!(number(&found, "details_only_older"), 1.0);
    assert!(number(&found, "word_overlap") > 0.5);
    assert_eq!(number(&found, "newer_is_longer"), 0.0);
}

#[test]
fn features_opposite_instructions_are_marked() {
    let found = features(&PairText {
        newer: "Never restart the proxy by hand.",
        older: "Restart the proxy by hand.",
    });
    assert_eq!(number(&found, "one_forbids"), 1.0);
}

#[test]
fn features_are_the_same_for_the_same_pair() {
    let pair = PairText {
        newer: "Use port 5440. It is FIXED.",
        older: "Use port 5432.",
    };
    assert_eq!(features(&pair), features(&pair));
    assert_eq!(number(&features(&pair), "newer_says_resolved"), 1.0);
}

#[test]
fn same_text_ignores_case_and_punctuation_but_not_a_flag() {
    assert!(same_text("Restart the proxy.", "restart the proxy"));
    assert!(!same_text("Run it with -n", "Run it with n"));
    assert!(!same_text("", ""));
}
