use std::collections::BTreeMap;

use chrono::Utc;
use serde_json::json;

use super::*;
use crate::change_record::ShellRun;
use crate::launch::fleet::decisions::test_support::{choice_body, jev_decider, stub_jev};
use crate::llm::decisions::Answer;
use crate::llm::decisions::record::DecisionMode;

#[path = "author_jev_facts_tests.rs"]
mod facts;
#[path = "author_jev_reuse_tests.rs"]
mod reuse;

fn edit(session: i64, text: &str) -> EditCall {
    EditCall {
        session_id: session,
        tool_use_id: session * 10,
        tool_name: "Write".to_owned(),
        at: Utc::now(),
        ran_from: Utc::now(),
        ran_to: None,
        failed: Some(false),
        input: Some(json!({"content": text})),
    }
}

fn run(session: i64) -> ShellRun {
    ShellRun {
        session_id: session,
        tool_use_id: session * 10,
        started: Utc::now(),
        finished: None,
        names_checkout: false,
        command: None,
        cwd: None,
    }
}

fn now_window() -> Window {
    Window {
        from: Utc::now(),
        to: Utc::now(),
    }
}

fn picked(key: &str, p: f64) -> Asked {
    Asked::answered(BTreeMap::from([(
        WHO.to_owned(),
        Answer::Choice {
            choice: key.to_owned(),
            probabilities: BTreeMap::from([(key.to_owned(), p)]),
            confidence: None,
        },
    )]))
}

fn body() -> serde_json::Value {
    choice_body(WHO, "s7", &["s3", "unknown"])
}

fn named(session: i64, probability: f64) -> Verdict {
    Verdict::Named {
        session,
        probability,
    }
}

#[test]
fn compose_a_candidate_key_gives_that_session() {
    assert_eq!(compose(&picked("s7", 0.9), 0, &[3, 7]), named(7, 0.9));
}

#[test]
fn compose_unknown_is_an_answer_that_names_nobody() {
    assert_eq!(
        compose(&picked("unknown", 0.9), 0, &[3, 7]),
        Verdict::Nobody
    );
}

#[test]
fn compose_a_pick_below_the_floor_names_nobody() {
    assert_eq!(compose(&picked("s7", 0.49), 0, &[3, 7]), Verdict::Nobody);
    assert_eq!(compose(&picked("s7", 0.5), 0, &[3, 7]), named(7, 0.5));
}

#[test]
fn compose_a_key_that_was_never_offered_is_no_answer() {
    assert_eq!(
        compose(&picked("s99", 0.9), 0, &[3, 7]),
        Verdict::Unanswered
    );
}

#[test]
fn compose_one_refused_file_of_a_joined_call_leaves_the_others_answered() {
    let mut asked = picked("s7", 0.9);
    asked.expected = 2;
    asked.answers.insert("who_2".to_owned(), Answer::Refusal);
    assert!(asked.failed());
    assert_eq!(compose(&asked, 0, &[3, 7]), named(7, 0.9));
    assert_eq!(compose(&asked, 1, &[3, 7]), Verdict::Unanswered);
}

fn options_of(asked: &BTreeMap<String, Question>, key: &str) -> (String, BTreeMap<String, String>) {
    match asked.get(key) {
        Some(Question::Choice {
            instructions,
            criteria,
        }) => (instructions.clone(), criteria.clone()),
        other => panic!("{key} is not a choice: {other:?}"),
    }
}

#[test]
fn the_question_says_of_each_session_what_code_saw_it_do() {
    let command = |session: i64, command: &str| ShellRun {
        command: Some(command.to_owned()),
        ..run(session)
    };
    let runs = [
        command(3, "cargo test"),
        command(4, "cd x && git -C /work merge -q --ff-only origin/main"),
        command(5, "sed -i s/a/b/ a.rs"),
        command(6, "git log --oneline | head; gh pr view 5"),
    ];
    let calls = [edit(7, "alpha")];
    let facts = Facts {
        path: "src/a.rs",
        calls: &calls,
        runs: &runs,
        after: None,
        changed: now_window(),
    };
    let sessions = [3, 4, 5, 6, 7];
    let (_, options) = options_of(&questions(&sessions, &[facts]), WHO);
    let seen = [
        Seen::Nothing,
        Seen::GitRewrote,
        Seen::Named,
        Seen::Nothing,
        Seen::Edited,
    ];
    for (session, seen) in sessions.iter().zip(seen) {
        let expected = format!("session {session}: {}", seen.says());
        assert_eq!(options.get(&key(*session)), Some(&expected));
    }
    assert!(options.contains_key(UNKNOWN));
    let shown = state(&sessions, &[facts]);
    assert_eq!(
        shown["candidate_sessions"][1]["seen_by_code"],
        Seen::GitRewrote.says()
    );
}

#[test]
fn git_and_gh_commands_that_leave_the_files_alone_do_not_count_as_rewriting() {
    for command in [
        "git pull",
        "(git stash)",
        "x=$(git checkout main 2>&1)",
        "gh pr merge 977 --merge",
        "git -c a=b rebase origin/main",
    ] {
        assert!(rewrites_the_folder(command), "{command}");
    }
    for command in [
        "git status",
        "git log --merges",
        "git diff merge",
        "gh pr list",
        "echo git",
        "digit merge",
    ] {
        assert!(!rewrites_the_folder(command), "{command}");
    }
}

#[test]
fn questions_about_several_files_ask_the_same_of_each_file_by_its_path() {
    let file = |path| Facts {
        path,
        calls: &[],
        runs: &[],
        after: None,
        changed: now_window(),
    };
    let asked = questions(&[3, 7], &[file("src/a.rs"), file("src/b.rs")]);
    for (key, path) in [("who", "`src/a.rs`"), ("who_2", "`src/b.rs`")] {
        assert!(options_of(&asked, key).0.contains(path), "{key}");
    }
    assert_eq!(asked.len(), 2);
}

#[test]
fn compose_a_failed_call_is_no_answer() {
    assert_eq!(
        compose(&Asked::failed_with("timeout"), 0, &[3, 7]),
        Verdict::Unanswered
    );
}

#[test]
fn a_call_that_ran_out_of_time_says_nothing_about_the_model() {
    let failed = |error: LlmError| about_this_call_only(&Asked::failed_with(&error.to_string()));
    assert!(failed(LlmError::Timeout));
    assert!(!failed(LlmError::Http { status: 502 }));
    assert!(!failed(LlmError::Transport("refused".to_owned())));
    assert!(!failed(LlmError::RateLimited { limit: 120 }));
}

async fn asked_with(status: u16, body: serde_json::Value) -> anyhow::Result<Option<Answered>> {
    let Some(db) = crate::store::persistence::test_support::acquire_ephemeral_db().await? else {
        return Ok(None);
    };
    let persist = db.persist().await?;
    let server = stub_jev(status, body).await;
    let decider = jev_decider(&server, &persist, POINT, DecisionMode::On);
    let facts = Facts {
        path: "a.rs",
        calls: &[],
        runs: &[],
        after: None,
        changed: now_window(),
    };
    let answered = ask(&decider, &[3, 7], &[facts]).await;
    persist.pool().close().await;
    db.cleanup().await?;
    Ok(Some(answered))
}

#[tokio::test]
async fn ask_with_an_answered_choice_names_the_session() -> anyhow::Result<()> {
    let Some(answered) = asked_with(200, body()).await? else {
        return Ok(());
    };
    assert_eq!(answered.verdicts, [named(7, 0.8)]);
    assert!(!answered.stopped);
    Ok(())
}

#[tokio::test]
async fn ask_with_a_failing_client_is_unanswered_and_stops() -> anyhow::Result<()> {
    let Some(answered) = asked_with(500, json!({})).await? else {
        return Ok(());
    };
    assert_eq!(answered.verdicts, [Verdict::Unanswered]);
    assert!(answered.stopped);
    Ok(())
}
