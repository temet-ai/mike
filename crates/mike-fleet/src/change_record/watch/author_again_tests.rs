use chrono::Duration;

use super::*;
use crate::llm::decisions::learning::reading::THIS_QUESTION;

fn at(seconds: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + Duration::seconds(seconds)
}

fn call(session: i64, tool: &str, command: Option<&str>) -> Call {
    Call {
        example: 1,
        path: "src/a.rs".to_owned(),
        tool_use_id: session * 10,
        session_id: session,
        tool_name: tool.to_owned(),
        command: command.map(str::to_owned),
        started: at(session),
    }
}

fn example(source: &str, target: &str) -> Example {
    Example {
        id: 1,
        point: author_jev::POINT.to_owned(),
        variant: author_jev::QUESTION_SET.to_owned(),
        axis: author_jev::WHO.to_owned(),
        item_key: "change:5".to_owned(),
        group_key: "session:7".to_owned(),
        decided_at: at(100),
        known_at: at(100),
        source: source.to_owned(),
        source_version: 1,
        source_key: "tool_use:70".to_owned(),
        writer: "session".to_owned(),
        target: target.to_owned(),
    }
}

fn calls() -> [Call; 3] {
    [
        call(3, "Bash", Some("cargo test")),
        call(4, "Edit", None),
        call(7, "Bash", Some("cat > src/a.rs <<E")),
    ]
}

fn offered(source: &str, target: &str) -> Option<(Vec<String>, Value)> {
    let row = again(&example(source, target), &calls())?;
    assert_eq!(row.key(), example(source, target).key());
    let ask = row.ask?;
    assert_eq!(ask.get(THIS_QUESTION), None);
    let sessions = ask["state"]["candidate_sessions"].as_array()?;
    let ids = sessions.iter().filter_map(|one| one["id"].as_str());
    Some((ids.map(str::to_owned).collect(), ask["state"].clone()))
}

#[test]
fn every_session_at_work_is_offered_with_what_it_ran() {
    let Some((offered, state)) = offered(SHELL_TEXT, "s7") else {
        panic!("no text");
    };
    assert_eq!(offered, ["s3", "s4", "s7"]);
    assert_eq!(state["changed_file"], "src/a.rs");
    let [ran, edited, wrote] = [0, 1, 2].map(|at| &state["candidate_sessions"][at]);
    assert_eq!(ran["commands_during_the_change"], json!(["cargo test"]));
    assert_eq!(edited["edits_of_the_file"][0]["tool"], "Edit");
    assert_eq!(wrote["seen_by_code"], "one of its commands names the file");
}

#[test]
fn the_author_is_not_offered_where_none_of_the_others_did_it() {
    let offered = offered(OTHERS_DID_NOT, author_jev::UNKNOWN).map(|(offered, _)| offered);
    assert_eq!(offered, Some(vec!["s3".to_owned(), "s4".to_owned()]));
}

#[test]
fn an_example_whose_proof_is_gone_has_no_text() {
    let others = &calls()[..2];
    assert!(again(&example(SHELL_TEXT, "s7"), others).is_none());
}
