use super::standing_file_ids;
use crate::lesson_delivery::origin::tether_line_ids;

fn text_body(text: &str) -> Vec<u8> {
    format!(r#"{{"messages":[{{"role":"user","content":[{{"type":"text","text":"{text}"}}]}}]}}"#)
        .into_bytes()
}

fn rules_reminder(project: &str, dash: &str, tags: &[&str]) -> String {
    let lines: String = tags
        .iter()
        .map(|tag| format!(r"{tag} [correction] keep it short\n"))
        .collect();
    format!(
        r"<system-reminder>\nContents of /work/{project}/.claude/rules/mike-lessons.md (project instructions, checked into the codebase):\n\n<!-- mike-learning-generated:v1 -->\n# {project} {dash} lessons mike learned for this project\n\nMike writes this file from the project's accepted lessons and replaces it on each promotion run; change a lesson in mike, not here. Each line starts with the lesson's tag and revision.\n\n{lines}\nContents of /work/{project}/.claude/rules/other.md:\n\n[lesson:999 rev:1] not the standing file\n</system-reminder>"
    )
}

#[test]
fn standing_file_ids_reads_every_tag_line_of_the_rules_file_block() {
    let body = text_body(&rules_reminder(
        "proj",
        "—",
        &["[lesson:4133 rev:1]", "[lesson:4132 rev:2]", "[lesson:7]"],
    ));
    assert_eq!(standing_file_ids(&body), vec![4133, 4132, 7]);
}

#[test]
fn standing_file_ids_reads_a_heading_whose_dash_arrives_json_escaped() {
    let body = text_body(&rules_reminder("proj", r"—", &["[lesson:12 rev:3]"]));
    assert_eq!(standing_file_ids(&body), vec![12]);
}

#[test]
fn standing_file_ids_heading_without_tag_lines_gives_nothing() {
    let body = text_body(&rules_reminder("proj", "—", &[]));
    assert!(standing_file_ids(&body).is_empty());
}

#[test]
fn standing_file_ids_two_blocks_give_their_union() {
    let first = rules_reminder("proj", "—", &["[lesson:1 rev:1]", "[lesson:2 rev:1]"]);
    let second = rules_reminder("proj", "—", &["[lesson:2 rev:2]", "[lesson:3 rev:1]"]);
    let body = text_body(&format!("{first} and after compaction {second}"));
    assert_eq!(standing_file_ids(&body), vec![1, 2, 3]);
}

#[test]
fn standing_file_ids_tether_line_alone_gives_nothing() {
    let body = text_body(
        r"<system-reminder>\nprompt.submit hook additional context:\nLesson recorded from earlier sessions in this project [lesson:4098] [correction]: Never wait on deploys.\n</system-reminder>",
    );
    assert_eq!(tether_line_ids(&body), vec![4098]);
    assert!(standing_file_ids(&body).is_empty());
}

#[test]
fn standing_file_ids_file_read_back_in_a_tool_result_gives_nothing() {
    let body = format!(
        r#"{{"messages":[{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"t1","content":"{}"}}]}}]}}"#,
        r"     1\t<!-- mike-learning-generated:v1 -->\n     2\t# proj — lessons mike learned for this project\n     3\t\n     4\tMike writes this file.\n     5\t\n     6\t[lesson:41 rev:1] [preference] keep it short\n     7\t[lesson:42 rev:1] [correction] say why\n"
    )
    .into_bytes();
    assert!(standing_file_ids(&body).is_empty());
}

#[test]
fn standing_file_ids_heading_words_inside_a_sentence_give_nothing() {
    let body = text_body(
        r"the lessons mike learned for this project are listed below\n[lesson:5 rev:1] [correction] pasted\n",
    );
    assert!(standing_file_ids(&body).is_empty());
}
