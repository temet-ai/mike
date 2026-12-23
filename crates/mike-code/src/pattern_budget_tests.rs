use super::*;

const LARGE: &str = r"\w{1,180}";

fn charged(yaml: &str) -> Result<(), String> {
    PatternBudget::new().charge_file(yaml)
}

fn many_patterns(pattern: &str, count: usize) -> String {
    let one = format!("{{regex: '{pattern}'}},");
    format!("rule: {{any: [{}]}}", one.repeat(count))
}

#[test]
fn charge_file_pattern_too_large_once_compiled_is_refused_wherever_it_stands() {
    for rule in [
        "rule: {regex: 'LARGE'}",
        "rule: {all: [{kind: a}, {not: {regex: 'LARGE'}}]}",
        "rule: [a, b, 'LARGE']",
        "rule: {2: 'LARGE'}",
        "id: a\n---\nconstraints: {A: {regex: 'LARGE'}}",
        "utils: {1: {regex: 'LARGE'}}",
        "fix: {template: a, expandStart: {regex: 'LARGE'}}",
        "transform: {B: {replace: {source: $A, replace: 'LARGE', by: ''}}}",
    ] {
        let answer = charged(&rule.replace("LARGE", LARGE));
        assert!(
            answer
                .as_ref()
                .is_err_and(|reason| reason.contains("too large")),
            "{rule}: {answer:?}"
        );
    }
    assert!(charged("transform: {B: !replace {source: $A, replace: a, by: ''}}").is_err());
    assert_eq!(
        charged("rule: {regex: '^\\w+$', pattern: 'a{1,180}'}\nmetadata: {1: [2, null, .5]}"),
        Ok(())
    );
}

#[test]
fn charge_file_shorthand_with_a_pattern_too_large_is_refused_in_every_spelling() {
    for call in [
        r"replace($A, replace='\w{1,180}', by='')",
        r"  replace  ( $A , by=[a, b],  replace = '\w{1,180}' )",
        r"replace($A, replace=\w{180}\w{180}\w{180}\w{180}, by=a)",
        r"replace($A, replace=a, replace='\w{1,180}', by=a)",
        r#"replace($A, replace="\\w\x7b1,180}", by=a)"#,
    ] {
        let rule = format!("transform:\n  message: |-\n    {call}\n");
        assert!(
            charged(&rule).is_err_and(|reason| reason.contains("too large")),
            "{call}"
        );
    }
    assert_eq!(
        charged("transform: {B: 'replace($A, replace=^.+, by=a)', C: 'replace(', D: 'a('}"),
        Ok(())
    );
}

#[test]
fn charge_file_many_patterns_that_fit_alone_are_refused_together() {
    assert_eq!(charged(&many_patterns(r"\w{1,40}", 16)), Ok(()));
    assert!(charged(&many_patterns(r"\w{1,40}", 65)).is_err_and(|reason| reason.contains("64 MB")));
}

#[test]
fn charge_file_pattern_with_many_groups_counts_once_for_each_group() {
    let groups = |count: usize| format!("{}{}", "()".repeat(count), r"\w{1,40}");
    assert_eq!(charged(&many_patterns(&groups(3), 1)), Ok(()));
    assert!(charged(&many_patterns(&groups(100), 1)).is_err_and(|reason| reason.contains("64 MB")));
}

#[test]
fn charge_file_thousands_of_small_patterns_and_rules_are_accepted() {
    assert_eq!(charged(&many_patterns("^unwrap$", 5_000)), Ok(()));
    assert_eq!(charged(&"rule: {regex: 'a'}\n---\n".repeat(2_000)), Ok(()));
}
