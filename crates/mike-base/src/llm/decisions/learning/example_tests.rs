use serde_json::json;

use super::example::{NewExample, axis_of, checked, split_option};

fn example() -> NewExample {
    let at = chrono::DateTime::UNIX_EPOCH;
    NewExample {
        point: "mail_reply_link".to_owned(),
        variant: "mail_reply_link_v1".to_owned(),
        axis: "which".to_owned(),
        item_key: "message:1".to_owned(),
        group_key: "session:1".to_owned(),
        session_id: Some(1),
        decided_at: at,
        available_at: at,
        features: json!({"opt/m1/age": 1.0, "opt/none/age": 0.0}),
        target: "m1".to_owned(),
        incumbent: None,
        ask: None,
        writer: "session".to_owned(),
        source: "explicit_reply".to_owned(),
        source_version: 1,
        source_key: "message:1".to_owned(),
    }
}

fn fault(change: impl FnOnce(&mut NewExample)) -> String {
    let mut changed = example();
    change(&mut changed);
    checked(&[changed]).map_or_else(|error| error.to_string(), |()| "none".to_owned())
}

#[test]
fn axis_of_numbered_keys_names_the_question_only() {
    assert_eq!(axis_of("lesson_3302"), "lesson_*");
    assert_eq!(axis_of("clause_C2_0"), "clause_C*_*");
    assert_eq!(axis_of("reaction"), "reaction");
}

#[test]
fn checked_well_formed_example_passes() {
    assert_eq!(fault(|_| {}), "none");
}

#[test]
fn checked_target_written_by_a_model_is_refused() {
    for writer in ["claude", "jev", "our_model", "mixed", "silence", "unknown"] {
        assert!(fault(|e| e.writer = writer.to_owned()).contains("may not write a target"));
    }
}

#[test]
fn checked_malformed_features_are_refused() {
    assert!(fault(|e| e.features = json!({"age": "old"})).contains("not a number"));
    assert!(fault(|e| e.features = json!({"age": null})).contains("not a number"));
    assert!(fault(|e| e.features = json!([1])).contains("not an object"));
    assert!(fault(|e| e.features = json!({"m1/age": 1})).contains("opt/<option>/<name>"));
    assert!(fault(|e| e.target = "m9".to_owned()).contains("not among the options"));
}

#[test]
fn checked_axis_with_a_number_is_refused() {
    assert!(fault(|e| e.axis = "lesson_3302".to_owned()).contains("axis_of"));
}

#[test]
fn checked_same_evidence_twice_is_refused() {
    let twice = checked(&[example(), example()]).map_err(|error| error.to_string());
    assert!(twice.is_err_and(|error| error.contains("given twice")));
}

#[test]
fn split_option_takes_the_option_and_the_name() {
    assert_eq!(split_option("opt/m1/age"), Some(("m1", "age")));
    assert_eq!(split_option("age"), None);
    assert_eq!(split_option("opt/m1"), None);
    assert_eq!(split_option("opt//age"), None);
    assert_eq!(split_option("opt/m1/"), None);
}

#[test]
fn split_option_keeps_every_slash_of_a_path_in_the_option() {
    assert_eq!(
        split_option("opt/.claude/rules/deploy.md/closeness"),
        Some((".claude/rules/deploy.md", "closeness"))
    );
}

#[test]
fn checked_target_that_is_a_path_has_to_be_one_of_the_paths_offered() {
    let among_paths = |target: &str| {
        fault(|e| {
            e.features = json!({"opt/rules/a.md/closeness": 0.4, "opt/none/is_none": 1.0});
            e.target = target.to_owned();
        })
    };
    assert_eq!(among_paths("rules/a.md"), "none");
    assert_eq!(among_paths("none"), "none");
    assert!(among_paths("rules").contains("not among the options"));
    assert!(among_paths("rules/b.md").contains("not among the options"));
}
