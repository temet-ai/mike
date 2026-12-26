use std::collections::BTreeMap;

use super::*;
use crate::llm::decisions::Answer;

fn answered(describes: f64, unmentioned: f64) -> Asked {
    Asked::answered(BTreeMap::from([
        (
            DESCRIBES.to_owned(),
            Answer::Noul {
                noul: describes,
                confidence: None,
            },
        ),
        (
            UNMENTIONED.to_owned(),
            Answer::Noul {
                noul: unmentioned,
                confidence: None,
            },
        ),
    ]))
}

#[test]
fn compose_a_matching_message_gives_no_warning() {
    assert!(compose(&answered(0.95, 0.05), 1.0).warnings.is_empty());
}

#[test]
fn compose_a_message_about_something_else_names_the_gap() {
    let verdict = compose(&answered(0.1, 0.1), 1.0);
    assert_eq!(verdict.warnings.len(), 1);
    assert!(verdict.warnings[0].contains("does not seem to describe"));
}

#[test]
fn compose_unmentioned_work_names_the_gap() {
    let verdict = compose(&answered(0.9, 0.9), 1.0);
    assert_eq!(verdict.warnings.len(), 1);
    assert!(verdict.warnings[0].contains("does not mention"));
}

#[test]
fn compose_a_failed_call_gives_no_warning() {
    let verdict = compose(&Asked::failed_with("timeout"), 1.0);
    assert!(verdict.warnings.is_empty());
}

fn landed(message: &str) -> Landed<'_> {
    Landed {
        repo: "/srv/app",
        sha: "abc",
        message,
        seat: "worker-T1",
        session_db_id: None,
        fleet_id: None,
        task: Some("Parser: read quoted fields".to_owned()),
    }
}

fn changed(path: &str, line: &str, times: usize) -> String {
    let body = format!("+{line}\n").repeat(times);
    format!("diff --git a/{path} b/{path}\n@@ -1 +1 @@\n{body}")
}

#[test]
fn state_shows_a_part_of_every_file_and_names_what_it_leaves_out() {
    let diff = Diff {
        numstat: "900\t1\tsrc/a.rs\n1\t0\tsrc/z.rs\n9\t9\tCargo.lock".to_owned(),
        text: [
            changed("src/a.rs", "let filler_value = 1;", 900),
            changed("src/z.rs", "pub fn second_feature() {}", 1),
        ]
        .concat(),
    };
    let value = state(&landed("Fix the parser"), &diff);
    assert_eq!(value["files"][0]["path"], "src/a.rs");
    assert_eq!(value["files"][2]["is_generated"], true);
    let hunks = value["hunks"].as_str().unwrap_or_default();
    assert!(hunks.contains("second_feature"), "{hunks}");
    assert_eq!(value["names_the_diff_defines"][0], "second_feature");
    assert_eq!(value["share_of_the_change_shown"], 1.0);
}

#[test]
fn a_mismatch_is_not_claimed_when_most_of_the_change_was_not_shown() {
    let asked = answered(0.1, 0.1);
    let verdict = compose(&asked, 0.2);
    assert!(verdict.warnings.is_empty());
    assert_eq!(applied_of(&asked, &verdict, 0.2), "too_little_shown");
    let second_change_seen = compose(&answered(0.9, 0.9), 0.2);
    assert_eq!(second_change_seen.warnings.len(), 1);
}

#[test]
fn questions_ask_two_noul_questions() {
    assert_eq!(questions().len(), 2);
}

#[test]
fn applied_of_a_matching_message_is_passed() {
    let asked = answered(0.95, 0.05);
    assert_eq!(applied_of(&asked, &compose(&asked, 1.0), 1.0), "passed");
}

#[test]
fn applied_of_a_mismatched_message_is_warned() {
    let asked = answered(0.1, 0.1);
    assert_eq!(applied_of(&asked, &compose(&asked, 1.0), 1.0), "warned");
}

#[test]
fn applied_of_a_failed_call_is_none() {
    let asked = Asked::failed_with("timeout");
    assert_eq!(applied_of(&asked, &compose(&asked, 1.0), 1.0), "none");
}

#[test]
fn acted_on_is_what_the_warnings_were_made_from() {
    let asked = answered(0.3, 0.7);
    assert_eq!(acted_on(&asked, DESCRIBES, 1.0), Some(false));
    assert_eq!(acted_on(&asked, DESCRIBES, 0.2), None);
    assert_eq!(acted_on(&asked, UNMENTIONED, 0.2), Some(true));
    let fine = answered(0.5, 0.5);
    assert_eq!(acted_on(&fine, DESCRIBES, 1.0), Some(true));
    assert_eq!(acted_on(&fine, UNMENTIONED, 1.0), Some(false));
}
