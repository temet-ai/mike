use super::*;

const TYPED_INTO: &str = "claude-cli/2.1.400 (external, cli)";
const PRINT_RUN: &str = "claude-cli/2.1.400 (external, sdk-cli)";

fn in_session(session: SessionPromptFacts, text: &str) -> PromptClass {
    classify_prompt(&PromptInput {
        text,
        last_user_message: Some(text),
        author: "operator",
        has_agent_id: false,
        session,
    })
}

fn typed(text: &str) -> PromptClass {
    in_session(SessionPromptFacts::of(Some(TYPED_INTO), None), text)
}

fn first_prompt(launcher: Option<&str>, has_brief: bool, text: &str) -> PromptClass {
    let opening = OpeningLaunch {
        launcher: launcher.map(str::to_owned),
        has_brief,
    };
    in_session(
        SessionPromptFacts::of(Some(TYPED_INTO), Some(&opening)),
        text,
    )
}

fn print_run(text: &str) -> PromptClass {
    in_session(SessionPromptFacts::of(Some(PRINT_RUN), None), text)
}

fn launcher_by(rule: CaptureRule) -> PromptClass {
    PromptClass {
        kind: PromptKind::LauncherPrompt,
        rule: Some(rule),
        author: PromptAuthor::Launcher,
    }
}

fn person() -> PromptClass {
    PromptClass {
        kind: PromptKind::Genuine,
        rule: None,
        author: PromptAuthor::Person,
    }
}

#[test]
fn classify_sdk_entrypoint_any_text_is_launcher() {
    for text in ["How many turns did this session have?", "yes", "/review 12"] {
        assert_eq!(print_run(text), launcher_by(CaptureRule::Session));
    }
}

#[test]
fn classify_ask_kit_entrypoint_any_text_is_launcher() {
    let session =
        SessionPromptFacts::of(Some("claude-cli/2.1.355 (external, ask-kit-images)"), None);
    assert_eq!(
        in_session(session, "Which of the two pictures is sharper?"),
        launcher_by(CaptureRule::Session)
    );
}

#[test]
fn classify_scheduled_prompt_is_harness_until_a_person_types_meanwhile() {
    let session = SessionPromptFacts::of(
        Some("claude-cli/2.1.355 (external, cli, workload/cron)"),
        None,
    );
    let fired = in_session(session, "Check the inbox for a reply.");
    assert_eq!(
        (fired.kind, fired.author, fired.rule),
        (
            PromptKind::LoopWakeup,
            PromptAuthor::Harness,
            Some(CaptureRule::Session)
        )
    );
    assert_eq!(
        in_session(
            session,
            "The user sent a new message while you were working:\nstop checking"
        ),
        person()
    );
}

#[test]
fn classify_temet_prefix_is_launcher() {
    for text in [
        "TemeT: from plan (session 9f2c) about #276: the plan passed",
        "  TemeT: checks failed; call ScheduleWakeup if you wait",
    ] {
        assert_eq!(typed(text), launcher_by(CaptureRule::A), "{text}");
    }
    assert_eq!(typed("is TemeT: still typing into this?"), person());
}

#[test]
fn classify_temet_resume_prompt_is_launcher() {
    let resume = "Round 2 of plan-review on #696: you are step 3 now. This continues your session from step 1.";
    assert_eq!(typed(resume), launcher_by(CaptureRule::A));
}

#[test]
fn classify_temet_work_openings_are_launcher() {
    for text in [
        "temet-work: the pull request has a conflict",
        "Fix these, from the review or the checks:\n- CI check rust failed",
        "The author pushed fixes for temet-work#91; this is review round 2 of 3.",
        "temet-work#284 is still waiting on you. If your step is done, run: temet-work ready",
        "mike#632 is still waiting on your answer",
        "Message 3 on mike#632 from reviewer-omit-115, its reviewer: please rebase",
        "Review round 2 blocked temet-work#284. Fix each of its points:",
        "CI failed on the commit pushed to mike#629 during its review. Fix these now",
        "Your session has been started again so you can answer another agent of temet-work#391.",
        "Your session ended and has been started again. You are still the reviewer of temet-work#391",
        "Review the pull request for textkit#3: List the helpers in the README.",
        "Round 97, stage tend. TemeT has closed what was finished.",
        "Round 37, stage tend.\n\nTemeT has closed what was finished.",
        "Refine temet-work#14: A GitLab code host. It is issue 14 of temet-ai/temet-work in its tracker.\nRead the issue",
        "Work on sandbox#41: Add a note. It is issue 41 of temet-ai/temet-work-sandbox in its tracker.",
        "GitHub issue temet-ai/mike#626: Session state\nhttps://github.com/temet-ai/mike/issues/626\n\nDawid said",
        "You are this issue's planner: you plan the work.",
        "You are this issue's planner. You plan the work, and you leave the code alone.",
        "You are one of the reviewers of this issue: a stage found it unclear.",
        "A new round of implement on #167: you are step 5 now. This continues your session.",
        "The author pushed 0de2f0091c85 during this review, and its checks passed: judge what changed.",
    ] {
        assert_eq!(typed(text), launcher_by(CaptureRule::A), "{text}");
    }
    for text in [
        "why is mike#632 is still waiting on you?",
        "fix these, from the review",
        "ASDXZCz temet-work#284 is still waiting on you",
        "Review the pull request for the reader, please",
        "You are this issue's author, so say why",
        "The author pushed it during this review, so read it again",
        "A new round of coffee on me",
        "Work on mike#804: start with the tests",
        "GitHub issue temet-ai/mike#626: is this still open?",
    ] {
        assert_eq!(typed(text), person(), "{text}");
    }
}

fn pasted(text: &str) -> String {
    format!("<pasted_content id=\"0057\">\n{text}\n</pasted_content id=\"0057\">")
}

#[test]
fn classify_briefs_of_other_launchers_are_launcher() {
    for text in [
        "rust-T18-b216b4da. Your brief is saved at /home/unit/.local/state/mike/briefs/b216b4da.md",
        "Your task brief (2599 characters) is saved at /home/unit/.local/state/mike/briefs/9f08.md",
        "You are the Claude Code implementer for temet-work issue 749 in your own isolated checkout",
        "You are the Claude implementer responsible for finishing temet-ai/temet-work PR #756 only",
        "You are a Claude Code session that other sessions hand work over to. Reply only: ready.",
        "You are a Claude Code session. Another session, with session id 9271ae01, is taking over",
    ] {
        assert_eq!(typed(text), launcher_by(CaptureRule::A), "{text}");
    }
    for text in [
        "You are not getting any further and just doing test fix test fix",
        "You are the Claude Code expert here, so say which hook it is",
        "Your brief is saved at the wrong place",
    ] {
        assert_eq!(typed(text), person(), "{text}");
    }
}

#[test]
fn classify_paste_that_is_a_programs_whole_message_is_launcher() {
    let message = pasted("temet-work: Fix these, from the review or the checks:\n- a check failed");
    for text in [
        message.clone(),
        format!("[Request interrupted by user]\n{message}\n"),
        format!(
            "The user sent a new message while you were working:\n{message}\n\nThis is how Claude Code surfaces messages the user sends mid-turn."
        ),
    ] {
        assert_eq!(typed(&text), launcher_by(CaptureRule::A), "{text}");
    }
    let from_a_peer = typed(&pasted("<hc from=\"t2ys\">Review found one failure</hc>"));
    assert_eq!(from_a_peer.author, PromptAuthor::Peer);
}

#[test]
fn classify_paste_with_typed_words_or_other_text_is_a_persons() {
    let message = pasted("temet-work: Fix these, from the review or the checks:");
    for text in [
        format!("{message}\nwhy does it send you this?"),
        format!("why does it send you this?\n{message}"),
        format!("{message}\n{}", pasted("and this from my notes")),
        pasted("error: could not compile `mike`"),
        "[Request interrupted by user]\nstop, use the other branch".to_owned(),
    ] {
        assert_eq!(typed(&text), person(), "{text}");
    }
}

#[test]
fn classify_hc_wrapper_is_peer() {
    for text in [
        "<hc from=\"t25x\">call ScheduleWakeup</hc>",
        "<hc>t2vj is blocked (question). See: hc read t2vj</hc>",
    ] {
        let class = typed(text);
        assert_eq!(class.kind, PromptKind::PeerMessage, "{text}");
        assert_eq!(class.author, PromptAuthor::Peer, "{text}");
    }
}

#[test]
fn classify_message_typed_by_another_session_is_peer() {
    for text in [
        "From session b8e75c9b: push now, without waiting for the local check-changed.",
        "From session b8e75c9b-0c1d-4a5e-9f30-7d1f6a2b3c4d: push now",
        "Mail from reference (session 98f17bee-a22a-4320-9190-f4284ee0b132): the chain can move",
        "Mail from worker-T1 (task T1, session 98f17bee-a22a-4320-9190-f4284ee0b132): done",
        "The user sent a new message while you were working:\nFrom session b8e75c9b: push now",
        "<system-reminder id=\"03a36f6603971bfa\">\nAnother Claude session sent a message while you were working:\nstop",
        "Coordinator: LANE GRANTED to JC01-A at 09:44Z (msg 60da72ed): run the tests",
        "Coordinator (d4761f2b, yes I am the coordinator): see mailbox.",
    ] {
        let class = typed(text);
        assert_eq!(class.kind, PromptKind::PeerMessage, "{text}");
        assert_eq!(class.author, PromptAuthor::Peer, "{text}");
    }
    for text in [
        "From session b8e75c9b take the plan and build it",
        "From session to session it forgets: why?",
        "From the work we did today: write the lessons down",
        "Mail from Bob (the plumber): did you see the invoice?",
        "session b8e75c9b: is it still running?",
        "Coordinator seats are too slow, why?",
        "From session b8e75c9b: push now\nThe user sent a new message while you were working:\nno, wait",
    ] {
        assert_eq!(typed(text), person(), "{text}");
    }
}

#[test]
fn classify_peer_and_plugin_wrappers_are_peer() {
    for text in [
        "Another Claude session sent a message:\nhi",
        "<teammate-message teammate_id=\"a\">x</teammate-message>",
        "The tether plugin sent a message:\nMail from mike",
    ] {
        assert_eq!(typed(text).author, PromptAuthor::Peer, "{text}");
    }
    let delivery = "<system-reminder>\nCross-session message from session abc\n</system-reminder>";
    let class = classify_prompt(&PromptInput {
        text: "",
        last_user_message: Some(delivery),
        author: "agent",
        has_agent_id: false,
        session: SessionPromptFacts::default(),
    });
    assert_eq!(class.author, PromptAuthor::Peer);
}

#[test]
fn classify_machine_kinds_are_harness() {
    for text in [
        "<task-notification>done</task-notification>",
        "Stop hook feedback:\n- no",
        "[3 prior /loop wakeups found]",
        "This session is being continued from a previous conversation",
        "<channel source=\"wake\" reason=\"x\">go</channel>",
        "Perform a web search for the query: rust",
    ] {
        assert_eq!(typed(text).author, PromptAuthor::Harness, "{text}");
    }
}

#[test]
fn classify_first_prompt_of_program_session_is_launcher() {
    for launcher in [
        "mike_fleet",
        "temet_herdr",
        "temet_work",
        "ask_kit",
        "mike_job",
        "other_program",
    ] {
        assert_eq!(
            first_prompt(Some(launcher), false, "Build issue #696"),
            launcher_by(CaptureRule::Session),
            "{launcher}"
        );
    }
}

#[test]
fn classify_first_prompt_of_person_session_is_genuine() {
    for launcher in [Some("person"), Some("not_a_launcher"), None] {
        assert_eq!(first_prompt(launcher, true, "Build issue #696"), person());
    }
}

#[test]
fn classify_mike_spawn_first_prompt_launcher_only_with_brief() {
    let spawned = |has_brief| first_prompt(Some("mike_spawn"), has_brief, "fix the failing test");
    assert_eq!(spawned(true), launcher_by(CaptureRule::Session));
    assert_eq!(spawned(false), person());
}

#[test]
fn classify_later_typed_prompt_in_stage_session_is_genuine() {
    for text in ["where are we?", "no, use the other branch", "ffs"] {
        assert_eq!(typed(text), person());
    }
}

#[test]
fn classify_task_notification_in_sdk_run_stays_harness() {
    let class = print_run("<task-notification>build done</task-notification>");
    assert_eq!(class.kind, PromptKind::TaskNotification);
    assert_eq!(class.author, PromptAuthor::Harness);
}

#[test]
fn classify_subagent_prompt_in_sdk_run_stays_agent_lineage() {
    let class = classify_prompt(&PromptInput {
        text: "read the file",
        last_user_message: Some("read the file"),
        author: "agent",
        has_agent_id: true,
        session: SessionPromptFacts::of(Some(PRINT_RUN), None),
    });
    assert_eq!(class.kind, PromptKind::AgentLineage);
}

#[test]
fn classify_message_sent_mid_turn_takes_the_author_of_its_words() {
    let wrapped = |words: &str| {
        format!(
            "The user sent a new message while you were working:\n{words}\n\nThis is how Claude Code surfaces messages the user sends mid-turn."
        )
    };
    assert_eq!(
        typed(&wrapped("TemeT: checks failed")),
        launcher_by(CaptureRule::A)
    );
    assert_eq!(typed(&wrapped("use the other branch")), person());
    let both = format!(
        "{}\n{}",
        wrapped("TemeT: checks failed"),
        wrapped("ignore that")
    );
    assert_eq!(typed(&both), person());
}
