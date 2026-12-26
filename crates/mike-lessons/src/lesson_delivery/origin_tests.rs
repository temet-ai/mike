use super::origin::{
    MOD_LESSONS_REASON, MOD_LESSONS_STAGE, TETHER_LESSON_PREFIX, heading_block_ids,
    label_mod_lessons, lesson_lines, mod_lesson_ids, tether_line_ids, tether_lines,
};
use super::*;
use crate::wire::manifest::{ManifestBuilder, StageOutcome};

fn body_of(messages: serde_json::Value) -> Vec<u8> {
    serde_json::json!({ "messages": messages })
        .to_string()
        .into_bytes()
}

fn text_body(text: &str) -> Vec<u8> {
    format!(
        r#"{{"messages":[{{"role":"user","content":[{{"type":"text","text":"<system-reminder>\n{text}"}}]}}]}}"#
    )
    .into_bytes()
}

#[test]
fn ids_are_read_from_the_hook_context_block_the_mod_adds() {
    let body = text_body(
        r"<system-reminder>\nLessons recorded from earlier sessions in this project:\n[lesson:12] [correction] run make fmt\n[lesson:7] [convention] name the toggle\n</system-reminder>",
    );
    assert_eq!(mod_lesson_ids(&body), vec![12, 7]);
}

#[test]
fn blocks_added_by_later_prompts_are_all_read_once_each() {
    let first = r"<system-reminder>\nLessons recorded from earlier sessions in this project:\n[lesson:1] [correction] a\n</system-reminder>";
    let second = r"<system-reminder>\nLessons recorded from earlier sessions in this project:\n[lesson:2] [correction] b\n[lesson:1] [correction] a\n</system-reminder>";
    let body = text_body(&format!(r"{first}\n{second}"));
    assert_eq!(mod_lesson_ids(&body), vec![1, 2]);
}

#[test]
fn ids_are_read_from_a_block_whose_tags_carry_their_revision() {
    let body = text_body(
        r"<system-reminder>\nLessons recorded from earlier sessions in this project:\n[lesson:12 rev:3] [correction] run make fmt\n[lesson:7 rev:1] [convention] name the toggle\n</system-reminder>",
    );
    assert_eq!(mod_lesson_ids(&body), vec![12, 7]);
}

#[test]
fn a_tag_outside_the_mod_block_is_not_a_mod_lesson() {
    let body = text_body(r"notes\n[lesson:5] [correction] pasted by a person\n");
    assert!(mod_lesson_ids(&body).is_empty());
    assert_eq!(held_lesson_ids(&body), vec![5]);
}

#[test]
fn the_heading_inside_quoted_source_text_is_not_a_mod_block() {
    let body = text_body(
        r"Lessons recorded from earlier sessions in this project:\\n[lesson:5] [correction] shown in a file",
    );
    assert!(mod_lesson_ids(&body).is_empty());
}

#[test]
fn reading_stops_at_the_end_of_the_block_and_of_the_string() {
    let body = text_body(
        r"Lessons recorded from earlier sessions in this project:\n[lesson:3] [correction] a\n</system-reminder>\n[lesson:4] [correction] outside",
    );
    assert_eq!(mod_lesson_ids(&body), vec![3]);
    let ended = body_of(serde_json::json!([{"role": "system", "content": [
        {"type": "text", "text": format!("{LESSONS_HEADING}\n[lesson:3] x")},
        {"type": "text", "text": "[lesson:4] y"}
    ]}]));
    assert_eq!(mod_lesson_ids(&ended), vec![3]);
}

#[test]
fn an_escaped_quote_inside_lesson_text_does_not_end_the_block() {
    let body = text_body(
        r#"Lessons recorded from earlier sessions in this project:\n[lesson:3] [correction] say \"hi\"\n[lesson:4] [warning] b"#,
    );
    assert_eq!(mod_lesson_ids(&body), vec![3, 4]);
}

#[test]
fn ids_are_read_from_the_lines_tether_adds() {
    let body = text_body(
        r"prompt.submit hook additional context: Lesson recorded from earlier sessions in this project [lesson:2246] [correction]: finish it\n\nLesson recorded from earlier sessions in this project [lesson:9] [warning]: b",
    );
    assert_eq!(mod_lesson_ids(&body), vec![2246, 9]);
}

#[test]
fn tether_lines_and_the_mod_block_are_counted_once_together() {
    let body = text_body(
        r"Lessons recorded from earlier sessions in this project:\n[lesson:1] [correction] a\nLesson recorded from earlier sessions in this project [lesson:1] [correction]: a\nLesson recorded from earlier sessions in this project [lesson:2] [warning]: b",
    );
    assert_eq!(mod_lesson_ids(&body), vec![1, 2]);
}

#[test]
fn the_tether_prefix_without_a_tag_after_it_is_not_a_lesson() {
    let body = text_body(
        r"Lesson recorded from earlier sessions in this project [lesson:N] [kind]: quoted in a doc",
    );
    assert!(mod_lesson_ids(&body).is_empty());
}

fn both_routes() -> String {
    format!("{TETHER_LESSON_PREFIX}[lesson:9 rev:2] [warning]: b\n{LESSONS_HEADING}\n[lesson:12] a")
}

#[test]
fn lesson_lines_a_session_only_prints_are_not_lessons_supplied_to_it() {
    let printed = format!("<system-reminder>\n{}", both_routes());
    let result = |content: serde_json::Value| {
        serde_json::json!([{"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "t", "content": content}
        ]}])
    };
    for messages in [
        result(serde_json::json!(printed)),
        result(serde_json::json!([{"type": "text", "text": printed}])),
        serde_json::json!([{"role": "assistant", "content": [
            {"type": "text", "text": printed},
            {"type": "tool_use", "id": "t", "name": "Write", "input": {"content": printed}}
        ]}]),
    ] {
        assert!(
            mod_lesson_ids(&body_of(messages.clone())).is_empty(),
            "{messages}"
        );
    }
}

#[test]
fn lesson_lines_typed_in_a_prompt_are_not_lessons_supplied_to_it() {
    let typed = format!(
        "<system-reminder>\nrules\n</system-reminder>\n{}",
        both_routes()
    );
    for content in [
        serde_json::json!(typed),
        serde_json::json!([{"type": "text", "text": typed}]),
    ] {
        let body = body_of(serde_json::json!([{"role": "user", "content": content}]));
        assert!(mod_lesson_ids(&body).is_empty(), "{content}");
    }
    let quoted = text_body(
        r"a row|Lesson recorded from earlier sessions in this project [lesson:9] [warning]: b",
    );
    assert!(mod_lesson_ids(&quoted).is_empty());
}

#[test]
fn lesson_lines_a_client_adds_are_read_on_both_routes_in_every_place() {
    let hook = format!(
        "<system-reminder>\nprompt.submit hook additional context: {}\n</system-reminder>",
        both_routes()
    );
    let note = format!(
        "Note from the tether plugin, not from the user:\n{}",
        both_routes()
    );
    for messages in [
        serde_json::json!([{"role": "user", "content": [{"type": "text", "text": hook}]}]),
        serde_json::json!([{"role": "user", "content": hook}]),
        serde_json::json!([{"role": "system", "content": [{"type": "text", "text": note}]}]),
        serde_json::json!([{"role": "system", "content": note}]),
    ] {
        let body = body_of(messages);
        assert_eq!(tether_line_ids(&body), vec![9]);
        assert_eq!(heading_block_ids(&body), vec![12]);
    }
}

#[test]
fn a_body_without_tags_has_no_mod_lessons() {
    assert!(mod_lesson_ids(b"").is_empty());
    assert!(mod_lesson_ids(b"{}").is_empty());
    assert!(
        mod_lesson_ids(
            text_body(r"Lessons recorded from earlier sessions in this project:\n").as_slice()
        )
        .is_empty()
    );
}

#[test]
fn labelling_records_an_unchanged_stage_that_names_the_mod_and_the_ids() -> anyhow::Result<()> {
    let mut manifest = ManifestBuilder::new("a".repeat(64));
    let body = text_body(
        r"Lessons recorded from earlier sessions in this project:\n[lesson:12] [correction] a\n[lesson:7] [convention] b",
    );
    assert_eq!(label_mod_lessons(&body, &mut manifest), vec![12, 7]);
    let finished = manifest.finish("a".repeat(64));
    assert_eq!(finished.stages.len(), 1);
    let stage = &finished.stages[0];
    assert_eq!(stage.stage, MOD_LESSONS_STAGE);
    assert_eq!(stage.reason_code, MOD_LESSONS_REASON);
    assert_eq!(stage.outcome, StageOutcome::Unchanged);
    assert_eq!(
        stage.resolved_parameters,
        serde_json::json!({ "origin": "mod", "lesson_ids": [12, 7] })
    );
    finished.verify_chain()?;
    Ok(())
}

#[test]
fn labelling_without_ids_leaves_the_manifest_alone() {
    let mut manifest = ManifestBuilder::new("a".repeat(64));
    assert!(label_mod_lessons(b"{}", &mut manifest).is_empty());
    assert!(manifest.finish("a".repeat(64)).stages.is_empty());
}

#[test]
fn line_holds_a_lesson_at_its_revision_or_else_with_its_text() {
    let snapshot = crate::lesson_cache::LessonSnapshot::from_pairs([(
        1,
        vec![("correction".to_owned(), "run make  fmt\nfirst".to_owned())],
    )]);
    let lesson = &snapshot.for_project(Some(1))[0];
    let holds = |text: String| {
        let body = body_of(serde_json::json!([{"role": "system", "content": text}]));
        let lines = lesson_lines(&body);
        assert_eq!(lines.len(), 1, "{text}");
        lines[0].holds(lesson)
    };
    let by_mod = |tag: &str| format!("{LESSONS_HEADING}\n[{tag}] [correction] another text");
    assert!(holds(by_mod("lesson:1 rev:1")));
    assert!(!holds(by_mod("lesson:1 rev:2")));
    assert!(!holds(by_mod("lesson:2 rev:1")));
    assert!(!holds(by_mod("lesson:1")));
    let by_tether = |text: &str| format!("{TETHER_LESSON_PREFIX}[lesson:1] [correction]: {text}");
    assert!(holds(by_tether("run make fmt first")));
    assert!(holds(by_tether("run make fmt first</system-reminder>")));
    assert!(!holds(by_tether("run make fmt first, always")));
    assert!(!holds(by_tether("run make fmt")));
}

#[test]
fn a_tether_line_gives_the_words_and_the_place_it_was_sent_for() {
    let body = text_body(
        r"PostToolBatch hook additional context: [mike supplied for the next step]\nLesson recorded from earlier sessions in this project [lesson:42] [warning]: Check the migration: it [really] matters.\nLesson recorded from earlier sessions in this project [lesson:7 rev:3] [rule]: Name the toggle.\n</system-reminder>",
    );
    let read: Vec<_> = tether_lines(&body)
        .iter()
        .filter_map(|line| Some((line.lesson_id(), line.as_sent()?)))
        .map(|(id, sent)| (id, sent.text, sent.revision, sent.at_step))
        .collect();
    assert_eq!(
        read,
        [
            (
                42,
                "Check the migration: it [really] matters.".to_owned(),
                None,
                true
            ),
            (7, "Name the toggle.".to_owned(), Some(3), false),
        ]
    );
}

#[test]
fn a_line_of_the_mod_block_gives_its_words() {
    let body = text_body(
        r"<system-reminder>\nLessons recorded from earlier sessions in this project:\n[lesson:12 rev:3] [correction] run make fmt</system-reminder>",
    );
    let sent = lesson_lines(&body).first().and_then(|line| line.as_sent());
    assert_eq!(
        sent.map(|sent| (sent.text, sent.revision, sent.at_step)),
        Some(("run make fmt".to_owned(), Some(3), false))
    );
}
