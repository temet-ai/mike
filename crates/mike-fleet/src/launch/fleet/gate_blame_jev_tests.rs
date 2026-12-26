use std::collections::BTreeMap;

use serde_json::json;

use super::*;
use crate::launch::fleet::decisions::test_support::{
    choice_body, jev_decider, shared_db, stub_jev,
};
use crate::llm::decisions::Answer;
use crate::llm::decisions::record::DecisionMode;

fn change(files: &[&str]) -> Change {
    Change {
        files: files.iter().map(|f| (*f).to_owned()).collect(),
        ..Change::default()
    }
}

fn commits() -> Vec<(String, String)> {
    vec![
        ("aaaaaaaaaaaa".to_owned(), "worker-T1".to_owned()),
        ("bbbbbbbbbbbb".to_owned(), "worker-T2".to_owned()),
    ]
}

fn boom() -> String {
    format!("boom {}", uuid::Uuid::new_v4())
}

fn range(since: usize) -> Range {
    Range {
        passed: Some("0000000000000000".to_owned()),
        failed: "ffffffffffffffff".to_owned(),
        since,
        by_others: 1,
    }
}

fn picked(key: &str, p: f64) -> Asked {
    Asked::answered(BTreeMap::from([(
        WHOSE.to_owned(),
        Answer::Choice {
            choice: key.to_owned(),
            probabilities: BTreeMap::from([(key.to_owned(), p)]),
            confidence: None,
        },
    )]))
}

#[test]
fn compose_a_candidate_key_gives_that_candidate_with_its_probability() {
    assert_eq!(
        compose(&picked("c2", 0.9), 2),
        Some(Pick::Candidate {
            index: 1,
            probability: 0.9
        })
    );
}

#[test]
fn compose_none_gives_nobody() {
    assert_eq!(
        compose(&picked("none", 0.7), 2),
        Some(Pick::Nobody { probability: 0.7 })
    );
}

#[test]
fn compose_a_key_outside_the_list_gives_nothing() {
    assert_eq!(compose(&picked("c9", 0.9), 2), None);
}

#[test]
fn compose_a_failed_call_gives_nothing() {
    assert_eq!(compose(&Asked::failed_with("timeout"), 2), None);
}

#[test]
fn candidates_of_keeps_the_newest_twelve_and_their_lexical_evidence() {
    let many: Vec<(String, String)> = (0..15)
        .map(|n| (format!("{n:040}"), "worker".to_owned()))
        .collect();
    let changes: Vec<Change> = (0..15).map(|_| change(&["a.rs"])).collect();
    let found = vec![(14, Evidence::Touches("a.rs".to_owned()))];
    let candidates = candidates_of(&many, &changes, &found);
    assert_eq!(candidates.len(), 12);
    assert!(candidates[11].lexical.is_some());
    assert!(candidates[0].lexical.is_none());
}

#[test]
fn state_lists_each_candidate_with_its_files_and_the_output_tail() {
    let changes = vec![change(&["a.rs", "b.rs"]), change(&["c.rs"])];
    let commits = commits();
    let candidates = candidates_of(&commits, &changes, &[]);
    let state = state("error in a.rs:3", &candidates, &range(14));
    assert_eq!(state["failing_output_tail"], "error in a.rs:3");
    assert_eq!(state["commits_oldest_first"][0]["id"], "c1");
    assert_eq!(
        state["commits_oldest_first"][0]["files"],
        json!(["a.rs", "b.rs"])
    );
    assert_eq!(state["commits_oldest_first"][1]["seat"], "worker-T2");
    assert_eq!(state["last_green_commit"], "0000000000");
    assert_eq!(state["commits_of_this_run_not_listed"], 12);
}

#[test]
fn blame_of_a_candidate_names_one_suspect_judged_by_jev() {
    let changes = vec![change(&["a.rs"]), change(&["c.rs"])];
    let commits = commits();
    let candidates = candidates_of(&commits, &changes, &[]);
    let pick = Pick::Candidate {
        index: 1,
        probability: 0.8,
    };
    let Blame::Suspects(found) = blame_of(&pick, &candidates, 2) else {
        panic!("a suspect is named");
    };
    assert_eq!(found[0].seat, "worker-T2");
    assert_eq!(found[0].evidence, Evidence::Judged { percent: 80 });
}

#[tokio::test]
async fn judged_on_an_answered_choice_names_the_picked_commit() -> anyhow::Result<()> {
    let Some(handle) = shared_db().await? else {
        return Ok(());
    };
    let server = stub_jev(200, choice_body(WHOSE, "c2", &["c1", "none"])).await;
    let decider = jev_decider(&server, &handle, POINT, DecisionMode::On);
    let changes = vec![change(&["a.rs"]), change(&["c.rs"])];
    let commits = commits();
    let candidates = candidates_of(&commits, &changes, &[]);
    let found = judged(&decider, &candidates, &boom(), &range(2)).await;
    let Some(Blame::Suspects(suspects)) = found else {
        panic!("a suspect is named");
    };
    assert_eq!(suspects[0].commit, "bbbbbbbbbbbb");
    Ok(())
}

#[tokio::test]
async fn judged_with_a_failing_client_gives_nothing_so_the_lexical_rule_decides()
-> anyhow::Result<()> {
    let Some(handle) = shared_db().await? else {
        return Ok(());
    };
    let server = stub_jev(500, json!({})).await;
    let decider = jev_decider(&server, &handle, POINT, DecisionMode::On);
    let changes = vec![change(&["a.rs"])];
    let commits = commits();
    let candidates = candidates_of(&commits[..1], &changes, &[]);
    assert_eq!(
        judged(&decider, &candidates, &boom(), &range(1)).await,
        None
    );
    Ok(())
}

#[tokio::test]
async fn judged_in_shadow_records_and_changes_nothing() -> anyhow::Result<()> {
    let Some(handle) = shared_db().await? else {
        return Ok(());
    };
    let server = stub_jev(200, choice_body(WHOSE, "c1", &["none"])).await;
    let decider = jev_decider(&server, &handle, POINT, DecisionMode::Shadow);
    let changes = vec![change(&["a.rs"])];
    let commits = commits();
    let candidates = candidates_of(&commits[..1], &changes, &[]);
    assert_eq!(
        judged(&decider, &candidates, &boom(), &range(1)).await,
        None
    );
    Ok(())
}

#[test]
fn compose_a_machine_fault_an_older_commit_or_a_weak_guess_names_no_seat() {
    for key in ["machine", "older", "failed_before"] {
        let picked = compose(&picked(key, 0.9), 2);
        assert_eq!(picked, Some(Pick::Nobody { probability: 0.9 }), "{key}");
    }
    let guess = compose(&picked("c1", 0.3), 2);
    assert_eq!(guess, Some(Pick::Nobody { probability: 0.3 }));
}

#[test]
fn state_names_what_a_commit_shares_with_the_output() {
    let mut wrote = change(&["a.rs"]);
    wrote.words.insert("read_quotes".to_owned());
    let changes = vec![wrote];
    let commits = commits();
    let candidates = candidates_of(&commits[..1], &changes, &[]);
    let state = state("FAIL parser read_quotes", &candidates, &range(1));
    let shared = &state["commits_oldest_first"][0]["names_shared_with_the_output"];
    assert_eq!(*shared, json!(["read_quotes"]));
}

#[tokio::test]
async fn judged_without_a_green_commit_to_start_from_asks_nobody() -> anyhow::Result<()> {
    let Some(handle) = shared_db().await? else {
        return Ok(());
    };
    let server = stub_jev(200, choice_body(WHOSE, "c1", &["none"])).await;
    let decider = jev_decider(&server, &handle, POINT, DecisionMode::On);
    let changes = vec![change(&["a.rs"])];
    let commits = commits();
    let candidates = candidates_of(&commits[..1], &changes, &[]);
    let open = Range {
        passed: None,
        ..range(1)
    };
    assert_eq!(judged(&decider, &candidates, &boom(), &open).await, None);
    let asked = server.received_requests().await.unwrap_or_default();
    assert!(asked.is_empty());
    Ok(())
}

#[test]
fn answer_key_is_the_option_the_blame_came_from() {
    let key = |option: &str, p| answer_key(&picked(option, p), 2);
    assert_eq!(key("c2", 0.9).as_deref(), Some("c2"));
    assert_eq!(key("c2", 0.3).as_deref(), Some("none"));
    assert_eq!(key("machine", 0.9).as_deref(), Some("machine"));
}

#[test]
fn place_of_two_gates_of_one_commit_differs() {
    let at = |second| chrono::DateTime::from_timestamp(second, 0).unwrap_or_default();
    assert_eq!(place_of("abc", at(1)), "gate:abc/1000");
    assert_ne!(place_of("abc", at(1)), place_of("abc", at(2)));
}
