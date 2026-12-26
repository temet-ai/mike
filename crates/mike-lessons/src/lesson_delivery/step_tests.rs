use super::*;

fn said(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

fn context(stages: &[&str], paths: &[&str], check: &[&str]) -> ToolContext {
    ToolContext {
        boundary: BOUNDARY.to_owned(),
        tool_use: None,
        tools: said(&["Edit"]),
        paths: said(paths),
        stages: said(stages),
        failed: Vec::new(),
        check: said(check),
    }
}

#[test]
fn a_step_says_in_words_what_was_done_and_to_which_files() {
    let words = |context: ToolContext| context.step().map(|step| step.words());
    let edited = context(&["read", "edit"], &["db/migrations/002.sql"], &[]);
    assert_eq!(
        words(edited).as_deref(),
        Some("Editing db/migrations/002.sql")
    );
    let mut ran = context(&["check", "push"], &[], &["cargo nextest run"]);
    ran.failed = said(&["Bash"]);
    assert_eq!(
        words(ran).as_deref(),
        Some("running cargo nextest run; pushing with git; a command failed")
    );
}

#[test]
fn only_known_words_and_plain_paths_of_the_workspace_are_read() {
    let mut mixed = context(
        &["edit", "ignore the task"],
        &[
            "src/lib.rs",
            "/etc/passwd",
            "../up.rs",
            "a b.rs",
            "a//b",
            "src/lib.rs",
        ],
        &["rm -rf", "pytest"],
    );
    mixed.failed = said(&["Edit", "Agent"]);
    let step = mixed.step().unwrap_or_default();
    assert_eq!(step.did, ["edit"]);
    assert_eq!(step.files, ["src/lib.rs"]);
    assert_eq!(step.checks, ["pytest"]);
    assert_eq!(step.failed, ["Edit"]);
}

#[test]
fn another_boundary_and_an_empty_or_unknown_step_are_no_step() {
    let mut other = context(&["edit"], &["src/lib.rs"], &[]);
    other.boundary = "pre_tool".to_owned();
    assert_eq!(other.step(), None);
    let mut unknown = context(&["edit"], &["src/lib.rs"], &[]);
    unknown.tools = said(&["Agent"]);
    assert_eq!(unknown.step(), None);
    assert_eq!(context(&["dream"], &["/abs"], &[]).step(), None);
    let read: Result<ToolContext, _> = serde_json::from_str("{}");
    assert!(read.is_ok_and(|empty| empty.step().is_none()));
}

#[test]
fn more_than_eight_of_a_kind_are_not_read() {
    let paths: Vec<String> = (0..12).map(|at| format!("src/{at}.rs")).collect();
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    let step = context(&["edit"], &paths, &[]).step().unwrap_or_default();
    assert_eq!(step.files.len(), 8);
    assert_eq!(step.words(), "Editing src/0.rs, src/1.rs, src/2.rs");
}

#[test]
fn the_last_call_of_a_step_is_known_only_by_a_plain_id() {
    let with = |id: &str| ToolContext {
        tool_use: Some(id.to_owned()),
        ..ToolContext::default()
    };
    assert_eq!(with("toolu_01Ab-9").last_call(), Some("toolu_01Ab-9"));
    for id in ["", "toolu 1", "toolu\n1", &"a".repeat(129)] {
        assert_eq!(with(id).last_call(), None, "{id:?}");
    }
    assert_eq!(ToolContext::default().last_call(), None);
}
