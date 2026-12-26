use super::discovery::{Discovery, EarlierLesson, LaterResult, Overtaken, Sign, Signal, Survey};
use super::render_discoveries::{render_discoveries, render_overtaken};
use super::report::Report;

#[test]
fn questions_of_permission_link_the_three_requests_without_declaring_fault() {
    let report = Report {
        data: serde_json::json!({"permission_questions": [{
            "lessons": "8, 9", "session_uuid": "abc", "supplied": 11, "action": 12, "objection": 13
        }]}),
        ..Report::default()
    };
    let text = super::render_discoveries::render_permissions(&report).join("\n");
    for word in [
        "8, 9",
        "requests/11",
        "requests/12",
        "requests/13",
        "neither grants permission",
    ] {
        assert!(text.contains(word), "{text}");
    }
}

fn recovery() -> Discovery {
    Discovery {
        project_id: 1,
        session_id: 2,
        turn_id: 3,
        request_id: 15,
        kind: "recovered_cargo_test".to_owned(),
        request_ids: vec![11, 12, 13, 14, 15],
        signal: Signal::RecoveredCheck,
        project: "/work/app".to_owned(),
        session_uuid: "abc".to_owned(),
        actor: "main",
        agent_instance_id: None,
        check: Some("cargo_test"),
        failed_runs: 3,
        hidden_failures: 2,
        changes: 4,
        steps: 30,
        turns: 1,
        passed: Some(90),
        reaction: None,
        more_in_turn: 0,
        earlier_lessons: vec![EarlierLesson {
            lesson_id: 7,
            later_supplies: 6,
            later_sessions: 5,
        }],
    }
}

fn report(discoveries: Vec<Discovery>) -> Report {
    Report {
        discoveries,
        discovery_survey: Survey {
            sessions_read: 12,
            quick_fixes: 1,
            already_saved: 2,
            ..Survey::default()
        },
        ..Report::default()
    }
}

#[test]
fn discoveries_say_what_failed_what_passed_and_where_to_read_it() {
    let text = render_discoveries(&report(vec![recovery()])).join("\n");
    for expected in [
        "Read from the tool calls and results of 12 sessions.",
        "Left out: 1 fix that took little work, and 2 whose turn saved a lesson after the success.",
        "### A failing check that passed after changes: 1",
        "`cargo_test` failed 3 times (2 only in the output, the tool call reported success) over 1 turn, then passed 90 after 4 changes.",
        "No reaction is known.",
        "Lesson 7 was saved while the check still failed; it went to 5 other sessions afterwards.",
        "Evidence: [11](http://localhost:9990/sessions/abc/requests/11), 3 between, [15](http://localhost:9990/sessions/abc/requests/15).",
        "### Verified work without a failed check: 0",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in\n{text}");
    }
}

#[test]
fn discoveries_past_the_shown_ones_are_counted() {
    let many = vec![recovery(); 23];
    let text = render_discoveries(&report(many)).join("\n");
    assert!(text.contains("- 3 more are in report.json, under discoveries."));
}

#[test]
fn discoveries_are_a_top_level_list_of_the_report_file() -> anyhow::Result<()> {
    let written = serde_json::to_value(report(vec![recovery()]))?;
    assert_eq!(written["discoveries"][0]["signal"], "recovered_check");
    assert_eq!(written["discoveries"][0]["request_ids"][4], 15);
    assert_eq!(written["discovery_survey"]["sessions_read"], 12);
    assert!(written["discovery_survey"].get("discoveries").is_none());
    Ok(())
}

#[test]
fn overtaken_advice_keeps_every_count_and_claims_no_harm() {
    let advice = Overtaken {
        lesson_id: 7,
        project: None,
        signs: vec![
            Sign::CheckPassedAfterSaving,
            Sign::FollowedAndDisputed,
            Sign::GivenAfterReplacement,
        ],
        supplies: 6,
        sessions: 5,
        used: 3,
        disputed: 1,
        corrected_anyway: 4,
        ignored: 2,
        not_applicable: 55,
        unjudged: 4,
        replacement_id: Some(8),
        supplies_after_replacement: 1,
        later_result: Some(LaterResult {
            session_uuid: "abc".to_owned(),
            check: "cargo_test",
            request_ids: vec![11, 15],
            passed_at: chrono::DateTime::UNIX_EPOCH,
        }),
    };
    let text = render_overtaken(&[advice]).join("\n");
    for expected in [
        "## Advice to read again: 1",
        "none of this shows that a lesson is wrong or did harm",
        "- Lesson 7 (no project), given to 5 sessions in this window:",
        "`cargo_test` failed when it was saved and passed later",
        "followed in 3 supplies and disputed in 1 supply",
        "replaced by lesson 8, and still given 1 time in this window",
        "3 uses, including 1 followed by a dispute. 4 corrections followed non-use, 2 ignored, 55 not applicable, 4 not judged.",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in\n{text}");
    }
}
