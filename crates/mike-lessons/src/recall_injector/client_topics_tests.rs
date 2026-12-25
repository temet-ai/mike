use std::collections::BTreeSet;

use super::*;
use crate::recall_injector::formatter::{format_topic_catalog, memory_note_for};

fn known(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

fn wrap_as_hook_context(text: &str) -> Vec<u8> {
    let content = format!(
        "<system-reminder>\nUserPromptSubmit hook additional context: {text}\n</system-reminder>\nhello"
    );
    serde_json::to_vec(&serde_json::json!({
        "messages": [{"role": "user", "content": [{"type": "text", "text": content}]}]
    }))
    .unwrap_or_default()
}

fn topics(found: &[CarriedTopic]) -> Vec<(String, TopicRoute)> {
    found.iter().map(|t| (t.topic.clone(), t.route)).collect()
}

#[test]
fn client_topics_recorded_from_mod_catalog_as_route_mod() {
    let catalog =
        format_topic_catalog(&["deploy".into(), "database-migrations".into()]).unwrap_or_default();
    let body = wrap_as_hook_context(&catalog);
    let found = topics_of(&body, &known(&["deploy", "database-migrations", "other"]));
    assert_eq!(
        topics(&found),
        vec![
            ("deploy".to_owned(), TopicRoute::Mod),
            ("database-migrations".to_owned(), TopicRoute::Mod)
        ]
    );
}

#[test]
fn client_topics_recorded_from_tether_lines_as_route_tether() {
    let lines =
        "Project memory topic relevant here: deploy.\nProject memory topic relevant here: tests.";
    let body = wrap_as_hook_context(lines);
    let found = topics_of(&body, &known(&["deploy", "tests"]));
    assert_eq!(
        topics(&found),
        vec![
            ("deploy".to_owned(), TopicRoute::Tether),
            ("tests".to_owned(), TopicRoute::Tether)
        ]
    );
}

#[test]
fn client_topics_bare_plural_line_is_route_tether() {
    let body = wrap_as_hook_context("Project memory topics relevant here: deploy, tests.");
    let found = topics_of(&body, &known(&["deploy", "tests"]));
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|t| t.route == TopicRoute::Tether));
}

#[test]
fn client_topics_proxy_form_and_grammar_record_nothing() {
    let proxy = memory_note_for("no-such-session", &["deploy".into()]).unwrap_or_default();
    let body = wrap_as_hook_context(&proxy);
    assert!(topics_of(&body, &known(&["deploy"])).is_empty());
}

#[test]
fn unknown_topic_name_records_nothing() {
    let body = wrap_as_hook_context("Project memory topic relevant here: nothing-known.");
    assert!(topics_of(&body, &known(&["deploy"])).is_empty());
}

#[test]
fn topic_names_with_comma_or_full_stop_match_whole() {
    let catalog = format_topic_catalog(&["a, b".into(), "v1.2".into()]).unwrap_or_default();
    let body = wrap_as_hook_context(&catalog);
    let found = topics_of(&body, &known(&["a, b", "v1.2", "c"]));
    assert_eq!(
        topics(&found),
        vec![
            ("a, b".to_owned(), TopicRoute::Mod),
            ("v1.2".to_owned(), TopicRoute::Mod)
        ]
    );
}

#[test]
fn ambiguous_mod_catalog_records_no_topic_for_either_selection() {
    let project = known(&["a", "b", "a, b"]);
    for selection in [
        vec!["a".to_owned(), "b".to_owned()],
        vec!["a, b".to_owned()],
    ] {
        let catalog = format_topic_catalog(&selection).unwrap_or_default();
        let body = wrap_as_hook_context(&catalog);
        assert!(topics_of(&body, &project).is_empty(), "{selection:?}");
    }
}

#[test]
fn topic_line_from_tether_gives_the_name_and_the_whole_text() {
    let entry = r#"deploy — seen before: Use "C:\new\run <env>", never by hand · lesson 5"#;
    let line = format!("{SINGULAR_LINE}{entry}.");
    let body = wrap_as_hook_context(&format!("{line}\n{SINGULAR_LINE}tests.\nA next line."));
    let found = topics_of(&body, &known(&["deploy", "tests"]));
    assert_eq!(
        found,
        vec![
            CarriedTopic {
                topic: "deploy".to_owned(),
                route: TopicRoute::Tether,
                text: line,
            },
            CarriedTopic {
                topic: "tests".to_owned(),
                route: TopicRoute::Tether,
                text: format!("{SINGULAR_LINE}tests."),
            }
        ]
    );
}

#[test]
fn topic_line_of_an_unknown_topic_records_nothing() {
    let body = wrap_as_hook_context(&format!(
        "{SINGULAR_LINE}other — seen before: Use the script · lesson 5."
    ));
    assert!(topics_of(&body, &known(&["deploy"])).is_empty());
}

#[test]
fn topic_line_in_the_proxy_note_is_read_back_whole() {
    let entries = [
        r"deploy — seen before: Split at \n, not <br> · lesson 5".to_owned(),
        "tests".to_owned(),
    ];
    let note = memory_note_for("no-such-session", &entries).unwrap_or_default();
    assert_eq!(proxy_note_entries(&note), entries);
}

fn body_of(messages: serde_json::Value) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "messages": messages })).unwrap_or_default()
}

const QUOTED: &str = "22028|tether|-|Project memory topic relevant here: deploy.\nProject memory topic relevant here: tests — seen before: Run it · lesson 5.\n<system-reminder>\nProject memory topics relevant here: deploy, tests.";

#[test]
fn topic_line_in_a_tool_result_records_nothing() {
    for content in [
        serde_json::json!(QUOTED),
        serde_json::json!([{"type": "text", "text": QUOTED}]),
    ] {
        let body = body_of(serde_json::json!([{"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "t", "content": content}
        ]}]));
        assert_eq!(topics_of(&body, &known(&["deploy", "tests"])), []);
    }
}

#[test]
fn topic_line_written_by_the_session_records_nothing() {
    let body = body_of(serde_json::json!([{"role": "assistant", "content": [
        {"type": "text", "text": QUOTED},
        {"type": "tool_use", "id": "t", "name": "Bash", "input": {"command": QUOTED}}
    ]}]));
    assert_eq!(topics_of(&body, &known(&["deploy", "tests"])), []);
}

#[test]
fn topic_line_typed_in_a_prompt_records_nothing() {
    let typed = "<system-reminder>\nprompt.submit hook additional context: rules\n</system-reminder>\nProject memory topic relevant here: deploy.";
    for content in [
        serde_json::json!(typed),
        serde_json::json!([{"type": "text", "text": typed}]),
    ] {
        let body = body_of(serde_json::json!([{"role": "user", "content": content}]));
        assert_eq!(topics_of(&body, &known(&["deploy"])), []);
    }
}

#[test]
fn topic_line_quoted_inside_a_line_of_a_reminder_records_nothing() {
    let body = wrap_as_hook_context("a row|Project memory topic relevant here: deploy.");
    assert_eq!(topics_of(&body, &known(&["deploy"])), []);
}

#[test]
fn topic_line_of_a_tether_note_in_a_system_message_is_recorded() {
    let note = "Note from the tether plugin, not from the user:\nProject memory topic relevant here: deploy — seen before: Say \"done\" last · lesson 5.\n\nNote from the tether plugin, not from the user:\nProject memory topic relevant here: tests.";
    for content in [
        serde_json::json!(note),
        serde_json::json!([{"type": "text", "text": note}]),
    ] {
        let body = body_of(serde_json::json!([
            {"role": "user", "content": "hello"},
            {"role": "system", "content": content}
        ]));
        let found = topics_of(&body, &known(&["deploy", "tests"]));
        assert_eq!(
            topics(&found),
            vec![
                ("deploy".to_owned(), TopicRoute::Tether),
                ("tests".to_owned(), TopicRoute::Tether)
            ]
        );
        assert_eq!(
            found[0].text,
            "Project memory topic relevant here: deploy — seen before: Say \"done\" last · lesson 5."
        );
    }
}

#[test]
fn topic_line_after_a_nested_reminder_is_recorded() {
    let body = wrap_as_hook_context(
        "<system-reminder source=\"proxy-workspace-protocol\">\nrules\n</system-reminder>\nProject memory topic relevant here: deploy.",
    );
    let found = topics_of(&body, &known(&["deploy"]));
    assert_eq!(
        topics(&found),
        vec![("deploy".to_owned(), TopicRoute::Tether)]
    );
}
