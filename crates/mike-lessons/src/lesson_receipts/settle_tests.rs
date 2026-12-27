use chrono::{DateTime, Utc};

use super::{
    Call, GitMove, LESSON_ACTION, Receipt, Unsettled, Verdict, Window, card, lesson, topic,
};
use crate::lesson_receipts::moment::Vocabulary;
use crate::lesson_receipts::obligation::read;

const REQUIRED: &str = "Run `tool check --all`.";
const FORBIDDEN: &str = "Never run `tool start --all`.";
const MOMENT: &str = "Before pushing a branch, read the diff.";

fn bash(use_id: i64, command: &str, before: bool) -> Call {
    Call {
        use_id,
        request_id: use_id,
        at: DateTime::<Utc>::UNIX_EPOCH,
        tool: "Bash".to_owned(),
        command: Some(command.to_owned()),
        slug: None,
        failed: None,
        before,
    }
}

fn thread(use_id: i64, tool: &str, slug: &str, before: bool) -> Call {
    Call {
        tool: tool.to_owned(),
        command: None,
        slug: Some(slug.to_owned()),
        ..bash(use_id, "", before)
    }
}

fn window(calls: Vec<Call>) -> Window {
    Window {
        turn_id: 7,
        exposed_at: Some(DateTime::<Utc>::UNIX_EPOCH),
        calls,
        ..Window::default()
    }
}

fn settle(text: &str, window: &Window) -> Receipt {
    lesson(&read(text, &Vocabulary::default()), window)
}

#[test]
fn lesson_followed_after_it_arrived_is_used_and_names_the_call() {
    let mut check = bash(4, "tool check --all", false);
    check.failed = Some(true);
    let receipt = settle(REQUIRED, &window(vec![check]));
    assert_eq!(receipt.result, Ok(Verdict::Used));
    assert_eq!(receipt.source_key, "tool:4");
    assert_eq!(receipt.followed, Some(true));
    assert_eq!(receipt.action_failed, Some(true));
    assert_eq!(receipt.both_ways, Some(false));
}

#[test]
fn lesson_is_not_credited_for_what_the_session_already_did_or_was_told() {
    let calls = vec![
        bash(1, "tool check --all", true),
        bash(4, "tool check --all", false),
    ];
    let receipt = settle(REQUIRED, &window(calls));
    assert_eq!(receipt.result, Err(Unsettled::AlreadyDoing));
    assert_eq!(receipt.before_supply, Some(true));

    let told = Window {
        named_by_prompt: vec!["tool check".to_owned()],
        ..window(vec![bash(4, "tool check --all", false)])
    };
    assert_eq!(settle(REQUIRED, &told).result, Err(Unsettled::ToldByPrompt));
}

#[test]
fn lesson_that_forbids_what_the_session_ran_is_ignored() {
    let ran = window(vec![bash(4, "tool start --all", false)]);
    let receipt = settle(FORBIDDEN, &ran);
    assert_eq!(receipt.result, Ok(Verdict::Ignored));
    assert_eq!(receipt.followed, Some(false));

    let limited = "Never run `tool start --all` over ssh.";
    assert_eq!(
        settle(limited, &ran).result,
        Err(Unsettled::OpportunityUnclear)
    );
}

#[test]
fn lesson_with_both_the_wanted_and_the_banned_command_is_a_conflict() {
    let text = "Use `scripts/cx test`, never `cargo test`.";
    let both = window(vec![
        bash(4, "scripts/cx test", false),
        bash(5, "cargo test", false),
    ]);
    let receipt = settle(text, &both);
    assert_eq!(receipt.result, Err(Unsettled::Conflict));
    assert_eq!(receipt.followed, None);
}

#[test]
fn lesson_whose_action_never_came_is_unknown_and_not_ignored() {
    let receipt = settle(REQUIRED, &window(Vec::new()));
    assert_eq!(receipt.result, Err(Unsettled::OpportunityUnclear));
    assert_eq!((receipt.applicable, receipt.followed), (None, None));
    assert_eq!(
        settle("Keep it short.", &window(Vec::new())).result,
        Err(Unsettled::NoCheckableAction)
    );
}

#[test]
fn lesson_whose_moment_never_came_is_not_applicable_only_with_a_whole_capture() {
    let absent = Window {
        moment_seen: Some(false),
        ..window(Vec::new())
    };
    let receipt = settle(MOMENT, &absent);
    assert_eq!(receipt.result, Ok(Verdict::NotApplicable));
    assert_eq!(receipt.applicable, Some(false));
    assert_eq!(receipt.both_ways, Some(true));

    let broken = Window {
        unfinished_requests: 1,
        ..absent.clone()
    };
    assert_eq!(settle(MOMENT, &broken).result, Err(Unsettled::NoCapture));
    for moment_seen in [Some(true), None] {
        let window = Window {
            moment_seen,
            ..absent.clone()
        };
        assert_eq!(
            settle(MOMENT, &window).result,
            Err(Unsettled::OpportunityUnclear)
        );
    }
}

#[test]
fn lesson_whose_moment_came_applied_though_nothing_shows_it_was_followed() {
    let pushed = Window {
        moment_seen: Some(true),
        ..window(vec![bash(4, "git push -q origin main", false)])
    };
    let receipt = settle(MOMENT, &pushed);
    assert_eq!(receipt.result, Err(Unsettled::AdherenceUnknown));
    assert_eq!((receipt.applicable, receipt.followed), (Some(true), None));
    assert_eq!(receipt.source_key, "tool:4");
}

#[test]
fn lesson_that_no_answered_request_carried_was_not_exposed() {
    let unseen = Window {
        exposed_at: None,
        ..window(vec![bash(4, "tool check --all", false)])
    };
    assert_eq!(settle(REQUIRED, &unseen).result, Err(Unsettled::NotExposed));
}

#[test]
fn card_written_to_is_used_and_read_only_is_access() {
    let write = "mcp__mike__work_thread_checkpoint";
    let read = "mcp__mike__work_thread_get";
    let used = card("a", &window(vec![thread(4, write, "a", false)]));
    assert_eq!(used.result, Ok(Verdict::Used));

    let opened = card("a", &window(vec![thread(4, read, "a", false)]));
    assert_eq!(opened.result, Err(Unsettled::AccessedOnly));
    assert_eq!((opened.accessed, opened.followed), (Some(true), None));

    let known = card(
        "a",
        &window(vec![
            thread(1, read, "a", true),
            thread(4, write, "a", false),
        ]),
    );
    assert_eq!(known.result, Err(Unsettled::AlreadyDoing));

    let other = card("a", &window(vec![thread(4, write, "b", false)]));
    assert_eq!(other.result, Err(Unsettled::OpportunityUnclear));
    assert_eq!(other.accessed, Some(false));
}

#[test]
fn receipt_that_the_operator_judged_otherwise_is_a_conflict() {
    let absent = Window {
        moment_seen: Some(false),
        ..window(Vec::new())
    };
    let settled = settle(MOMENT, &absent);
    let against = settled.clone().beside_the_operator(Some("used"));
    assert_eq!(against.result, Err(Unsettled::Conflict));
    assert_eq!((against.applicable, against.followed), (None, None));
    assert_eq!(
        settled.clone().beside_the_operator(Some("not_applicable")),
        settled
    );
    assert_eq!(settled.clone().beside_the_operator(None), settled);

    let used = settle(REQUIRED, &window(vec![bash(4, "tool check --all", false)]));
    assert_eq!(used.clone().beside_the_operator(Some("came_back")), used);
    assert_eq!(
        used.beside_the_operator(Some("ignored")).result,
        Err(Unsettled::Conflict)
    );
}

#[test]
fn topic_recalled_is_access_and_never_use() {
    let recalled = topic(true, &window(Vec::new()));
    assert_eq!(recalled.result, Err(Unsettled::AccessedOnly));
    assert_eq!(recalled.accessed, Some(true));
}

const AHEAD: &str = "Before pushing, run `make check`.";

fn pushed(calls: Vec<Call>) -> Window {
    Window {
        moment_seen: Some(true),
        names_seen: Some(false),
        ..window(calls)
    }
}

fn acted(window: &Window) -> Option<bool> {
    settle(AHEAD, window).evidence["acted"].as_bool()
}

#[test]
fn an_order_whose_moment_passed_without_a_trace_of_it_was_missed() {
    let missed = pushed(vec![bash(4, "git push -q", false)]);
    assert_eq!(acted(&missed), Some(false));
    let receipt = settle(AHEAD, &missed);
    assert_eq!(receipt.result, Err(Unsettled::AdherenceUnknown));
    assert_eq!(receipt.evidence["names"], serde_json::json!(["make"]));

    let followed = Window {
        names_seen: Some(true),
        ..pushed(vec![
            bash(3, "make check", false),
            bash(4, "git push", false),
        ])
    };
    assert_eq!(acted(&followed), Some(true));
}

#[test]
fn an_order_is_not_missed_while_anything_could_still_explain_it() {
    let push = || bash(4, "git push -q", false);
    let mut blocked = push();
    blocked.failed = Some(true);
    let seen = |names_seen| Window {
        names_seen,
        ..pushed(vec![push()])
    };
    let gaps = Window {
        unfinished_requests: 1,
        ..pushed(vec![push()])
    };
    for (why, window) in [
        ("the push was refused", pushed(vec![blocked])),
        ("someone named the command", seen(Some(true))),
        ("nobody looked for the names", seen(None)),
        ("the capture has gaps", gaps),
        (
            "it was done before the lesson came",
            pushed(vec![bash(1, "make check", true), push()]),
        ),
        ("the moment never came", pushed(Vec::new())),
    ] {
        assert_eq!(acted(&window), None, "{why}");
    }
}

#[test]
fn a_receipt_notes_whether_the_moment_itself_came_and_not_what_was_ordered() {
    let came = |window: &Window| settle(AHEAD, window).evidence["moment_came"].as_bool();
    assert_eq!(came(&pushed(vec![bash(4, "git push", false)])), Some(true));
    assert_eq!(came(&pushed(vec![bash(4, "make check", false)])), None);
    let nowhere = Window {
        moment_seen: Some(false),
        ..pushed(vec![bash(4, "make check", false)])
    };
    assert_eq!(came(&nowhere), Some(false), "though it applied");
    assert_eq!(settle(AHEAD, &nowhere).applicable, Some(true));
}

fn moved(use_id: i64, did: &str) -> GitMove {
    GitMove {
        use_id,
        did: vec![did.to_owned()],
        event_id: 77,
    }
}

#[test]
fn a_script_that_is_proven_to_have_pushed_is_the_moment_and_names_its_event() {
    let shipped = |proven| Window {
        proven,
        moment_seen: Some(true),
        ..window(vec![bash(4, "scripts/ship", false)])
    };
    let receipt = settle(MOMENT, &shipped(vec![moved(4, "push")]));
    assert_eq!(receipt.applicable, Some(true));
    assert_eq!(receipt.source_key, "tool:4", "the call is still the proof");
    assert_eq!(receipt.evidence["moment_came"], true);
    assert_eq!(receipt.evidence["change_event"], 77);

    for (why, proven) in [
        ("nothing proves it", Vec::new()),
        ("another call pushed", vec![moved(5, "push")]),
        ("it only committed", vec![moved(4, "commit")]),
    ] {
        let receipt = settle(MOMENT, &shipped(proven));
        assert_eq!(receipt.applicable, None, "{why}");
        assert_eq!(receipt.evidence.get("moment_came"), None, "{why}");
    }
}

#[test]
fn a_push_that_its_own_command_shows_rests_on_no_event() {
    let pushed = Window {
        proven: vec![moved(4, "push")],
        ..window(vec![bash(4, "git push -q origin main", false)])
    };
    let receipt = settle(MOMENT, &pushed);
    assert_eq!(receipt.evidence["moment_came"], true);
    assert_eq!(receipt.evidence.get("change_event"), None);
}

#[test]
fn a_proven_push_before_the_lesson_came_is_not_its_moment() {
    let earlier = Window {
        proven: vec![moved(1, "push")],
        moment_seen: Some(true),
        ..window(vec![bash(1, "scripts/ship", true)])
    };
    assert_eq!(settle(MOMENT, &earlier).applicable, None);
}

fn passed(use_id: i64, command: &str) -> Call {
    Call {
        failed: Some(false),
        ..bash(use_id, command, true)
    }
}

fn one_turn(calls: Vec<Call>) -> Window {
    let earlier = calls.iter().filter(|call| call.before);
    Window {
        earlier_in_turn: earlier.map(|call| call.use_id).collect(),
        ..window(calls)
    }
}

#[test]
fn an_order_carried_out_only_before_it_arrived_names_that_call_and_credits_nothing() {
    let failed = Call {
        failed: Some(true),
        ..passed(3, "tool check --all")
    };
    let receipt = settle(
        REQUIRED,
        &one_turn(vec![
            passed(1, "tool check --all"),
            passed(2, "cd /w && tool check --all"),
            failed,
        ]),
    );
    assert_eq!(receipt.result, Err(Unsettled::AlreadyDoing));
    assert_eq!(receipt.source, LESSON_ACTION);
    assert_eq!(receipt.source_key, "tool:2", "the newest that worked");
    assert_eq!(receipt.evidence["tool_use_id"], 2);
    assert_eq!(receipt.evidence["action"], "tool check --all");
    assert_eq!(receipt.before_supply, Some(true));
    assert_eq!(receipt.action_failed, Some(false));
    assert_eq!((receipt.applicable, receipt.followed), (None, None));
}

#[test]
fn an_earlier_call_that_proves_no_unaided_success_leaves_the_receipt_unclear() {
    let check = |failed| Call {
        failed,
        ..passed(1, "tool check --all")
    };
    let worked = || check(Some(false));
    let two_orders = "Run `tool check --all`. Run `tool lint --all`.";
    let banned = "Use `scripts/cx test`, never `cargo test`.";
    let limited_ban = "Run `tool check --all`. Never run `tool start --all` over ssh.";
    let both = vec![passed(1, "scripts/cx test"), passed(2, "cargo test")];
    let started = vec![worked(), bash(4, "tool start --all", false)];
    for (why, text, window) in [
        ("it failed", REQUIRED, one_turn(vec![check(Some(true))])),
        (
            "its result is missing",
            REQUIRED,
            one_turn(vec![check(None)]),
        ),
        ("it was in another turn", REQUIRED, window(vec![worked()])),
        (
            "only one of two orders",
            two_orders,
            one_turn(vec![worked()]),
        ),
        ("the banned one ran too", banned, one_turn(both)),
        (
            "a limited ban may be broken",
            limited_ban,
            one_turn(started),
        ),
    ] {
        let receipt = settle(text, &window);
        assert_eq!(receipt.result, Err(Unsettled::OpportunityUnclear), "{why}");
        assert_eq!(receipt.before_supply, None, "{why}");
    }
}

#[test]
fn an_earlier_success_that_the_prompt_named_is_told_and_not_already_doing() {
    let told = Window {
        named_by_prompt: vec!["tool check".to_owned()],
        ..one_turn(vec![passed(1, "tool check --all")])
    };
    let receipt = settle(REQUIRED, &told);
    assert_eq!(receipt.result, Err(Unsettled::ToldByPrompt));
    assert_eq!(receipt.before_supply, Some(true));
}

#[test]
fn a_call_after_the_lesson_arrived_outweighs_an_earlier_success() {
    let again = Call {
        failed: Some(true),
        ..bash(4, "tool check --all", false)
    };
    let repeated = one_turn(vec![passed(1, "tool check --all"), again]);
    let receipt = settle(REQUIRED, &repeated);
    assert_eq!(receipt.result, Err(Unsettled::AlreadyDoing));
    assert_eq!(receipt.source_key, "tool:4");
    assert_eq!(receipt.action_failed, Some(true));
    assert_eq!(receipt.followed, Some(true));

    let broken = one_turn(vec![
        passed(1, "scripts/cx test"),
        bash(5, "cargo test", false),
    ]);
    let receipt = settle("Use `scripts/cx test`, never `cargo test`.", &broken);
    assert_eq!(receipt.result, Ok(Verdict::Ignored));
    assert_eq!(receipt.source_key, "tool:5");
}

#[test]
fn an_earlier_success_applies_only_through_a_moment_that_came_after_the_lesson() {
    let pushed = one_turn(vec![passed(1, "make check"), bash(4, "git push -q", false)]);
    let receipt = settle(AHEAD, &pushed);
    assert_eq!(receipt.result, Err(Unsettled::AlreadyDoing));
    assert_eq!((receipt.applicable, receipt.followed), (Some(true), None));
    assert_eq!(receipt.evidence["tool_use_id"], 1);
    assert_eq!(receipt.source_key, "tool:4", "the push shows it applied");
    assert_eq!(receipt.evidence["moment_came"], true);
    assert_eq!(receipt.evidence.get("acted"), None);

    let nowhere = Window {
        moment_seen: Some(false),
        ..one_turn(vec![passed(1, "make check")])
    };
    assert_eq!(settle(AHEAD, &nowhere).result, Ok(Verdict::NotApplicable));
    let gaps = Window {
        unfinished_requests: 1,
        ..nowhere
    };
    assert_eq!(settle(AHEAD, &gaps).result, Err(Unsettled::NoCapture));
}
