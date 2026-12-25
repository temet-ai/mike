use super::*;
use crate::lesson_cache::LessonRoute;

fn lesson(id: i64, text: &str) -> InjectableLesson {
    InjectableLesson {
        id,
        kind: "correction".to_owned(),
        text: text.to_owned(),
        topic: Some("deploy".to_owned()),
        agent_id: None,
        revision: 1,
        route: LessonRoute::Injection,
        source_session: None,
        audience: None,
        situational: false,
    }
}

#[test]
fn topic_line_entry_names_topic_first_sentence_and_lesson() {
    let lesson = lesson(
        41,
        "Deploy with the release script, e.g. from main.\nIt waits for the checks. Never by hand.",
    );
    assert_eq!(
        entry("deploy", &lesson),
        "deploy — seen before: Deploy with the release script, e.g. from main · lesson 41"
    );
}

#[test]
fn topic_line_entry_does_not_end_at_a_number_or_an_abbreviation() {
    for (text, sentence) in [
        ("1. Run up.sh first. 2. Then migrate.", "1. Run up.sh first"),
        (
            "See e.g. `cargo nextest` for the flags. More.",
            "See e.g. `cargo nextest` for the flags",
        ),
        (
            "Use PostgreSQL vs. MySQL here. More.",
            "Use PostgreSQL vs. MySQL here",
        ),
        ("No. 5 port is taken. More.", "No. 5 port is taken"),
        ("Never. Not on main. More.", "Never. Not on main"),
        ("It moved in 2026. More.", "It moved in 2026"),
    ] {
        assert_eq!(first_sentence(text), sentence);
    }
}

#[test]
fn topic_line_entry_of_a_lesson_without_a_full_stop_ends_at_its_paragraph() {
    let lesson = lesson(
        7,
        "Port 6667 is the test database\n\n- never the capture one",
    );
    assert_eq!(
        entry("ports", &lesson),
        "ports — seen before: Port 6667 is the test database · lesson 7"
    );
}

#[test]
fn topic_line_entry_of_a_long_sentence_is_cut_between_words() {
    let lesson = lesson(8, &"word ".repeat(100));
    let entry = entry("t", &lesson);
    let (_, sentence) = entry.split_once(SEEN_BEFORE).unwrap_or_default();
    assert!(sentence.ends_with("word… · lesson 8"), "{sentence}");
    assert!(
        sentence.chars().count() <= SENTENCE_CHARS + 12,
        "{sentence}"
    );
}

#[test]
fn topic_line_name_is_read_from_a_described_and_from_a_bare_entry() {
    let entries = [
        entry("v1.2 — next", &lesson(3, "Tag it first.")),
        "deploy".to_owned(),
    ];
    assert_eq!(names_of(&entries), ["v1.2 — next", "deploy"]);
}

#[test]
fn topic_line_entry_is_found_up_to_its_lesson_number() {
    assert_eq!(
        entry_in("deploy — seen before: Use the script · lesson 5. And more"),
        Some("deploy — seen before: Use the script · lesson 5")
    );
    assert_eq!(entry_in("deploy."), None);
    assert_eq!(entry_in("deploy — seen before: cut off"), None);
    assert_eq!(entry_in("deploy — seen before: x · lesson "), None);
}
