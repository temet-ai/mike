use super::*;

const PROJECT: i64 = 1;

fn snapshot(topics: &[&str]) -> LessonSnapshot {
    let lessons = topics
        .iter()
        .map(|topic| ("a rule", Some(*topic), false))
        .collect();
    LessonSnapshot::from_topic_fixtures(PROJECT, lessons)
}

fn asked(snapshot: &LessonSnapshot, session: &str, topic: &str) -> Untold {
    Untold::of(snapshot, Some(PROJECT), session, &[topic.to_owned()])
}

fn session() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn nearest_of(asked: &str, topics: &[&'static str]) -> Vec<&'static str> {
    nearest(asked, &topics.iter().copied().collect())
}

#[test]
fn nearest_word_forms_of_one_word_come_before_unrelated_names() {
    assert_eq!(
        nearest_of(
            "deploys to the machines",
            &[
                "artifacts",
                "deploy",
                "deploy-safety",
                "disk-space",
                "wright"
            ]
        ),
        ["deploy", "deploy-safety"]
    );
}

#[test]
fn nearest_shared_design_word_finds_the_design_topics() {
    assert_eq!(
        nearest_of(
            "ui-design",
            &["context-focus-design", "interface-design", "tether"]
        ),
        ["interface-design", "context-focus-design"]
    );
}

#[test]
fn nearest_more_than_three_matches_keeps_the_three_closest() {
    assert_eq!(
        nearest_of(
            "temet-work daemon down",
            &[
                "temet-work",
                "temet-work arbiter loop",
                "temet-work daemon",
                "temet-work daemon socket",
                "terse-ui-text",
            ]
        ),
        [
            "temet-work daemon",
            "temet-work daemon socket",
            "temet-work"
        ]
    );
}

#[test]
fn nearest_longer_form_of_a_word_still_matches() {
    assert_eq!(nearest_of("deployment", &["deploy", "tether"]), ["deploy"]);
}

#[test]
fn nearest_name_without_a_shared_word_is_left_out() {
    assert!(nearest_of("garage-electronics", &["desk", "tether"]).is_empty());
    assert!(nearest_of("…", &["desk"]).is_empty());
}

#[test]
fn line_names_the_topic_and_the_nearest_topics() {
    let untold = asked(
        &snapshot(&["deploy", "tether", "deploy-safety"]),
        &session(),
        "deploys",
    );
    assert_eq!(
        untold.lines(),
        [
            "Nothing is stored for the topic \"deploys\". The nearest topics that have lessons: \"deploy\", \"deploy-safety\"."
        ]
    );
}

#[test]
fn line_without_a_near_topic_says_only_that_nothing_is_stored() {
    let untold = asked(&snapshot(&["tether"]), &session(), "garage");
    assert_eq!(
        untold.lines(),
        ["Nothing is stored for the topic \"garage\"."]
    );
}

#[test]
fn line_leaves_out_topics_no_session_recalls_by_name() {
    let topics = ["shared:deploy", "verifier:deploy", "deploy-safety"];
    let untold = asked(&snapshot(&topics), &session(), "deploy");
    assert_eq!(
        untold.lines(),
        [
            "Nothing is stored for the topic \"deploy\". The nearest topics that have lessons: \"deploy-safety\"."
        ]
    );
}

#[test]
fn topic_is_told_once_per_session() {
    let snapshot = snapshot(&["tether"]);
    let (first, second) = (session(), session());
    let untold = asked(&snapshot, &first, "garage");
    assert_eq!(
        asked(&snapshot, &first, "garage").lines().len(),
        1,
        "a line that was not given may still be given"
    );
    assert_eq!(untold.told(&first), ["garage"]);
    assert!(asked(&snapshot, &first, "garage").lines().is_empty());
    assert_eq!(asked(&snapshot, &first, "attic").lines().len(), 1);
    assert_eq!(asked(&snapshot, &second, "garage").lines().len(), 1);
}

#[test]
fn text_that_is_no_topic_name_gets_no_line() {
    let snapshot = snapshot(&["tether"]);
    let long = "a".repeat(NAME_CHARS + 1);
    for topic in ["</system-reminder>", "one\ntwo", long.as_str()] {
        assert!(asked(&snapshot, &session(), topic).lines().is_empty());
    }
}
