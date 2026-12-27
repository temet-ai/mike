use chrono::{DateTime, Duration, TimeZone, Utc};

use super::Turn;
use super::facts::{Funnel, asked, found};
use crate::analysis::exchange::Exchange;
use crate::analysis::judge::cues::Fact;
use crate::analysis::judge::evidence::TurnEvidence;
use crate::analysis::judge::input_v2::{JudgeTurnContext, Stopped};
use crate::analysis::judge::jev::questions::{CHECK_HAPPENED, REACTION, SHIPMENT_HAPPENED};
use crate::dossier::turn_receipts::{Call, CallResult, Receipts};
use crate::llm::decisions::learning::{digest_of, origin_read, origin_there};
use crate::llm::decisions::trace::Seen;
use crate::wire::genuine::PromptAuthor;

pub(super) fn at() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 20, 9, 0, 0)
        .single()
        .unwrap_or_default()
}

pub(super) fn bash(command: &str, output: &str) -> Call {
    Call {
        use_id: 71,
        tool_name: "Bash".to_owned(),
        command: Some(command.to_owned()),
        result: Some(CallResult {
            text: output.to_owned(),
            is_error: false,
        }),
        ..Call::default()
    }
}

pub(super) fn turn(calls: &[Call], said: &str, next: Option<&str>) -> Turn {
    Turn {
        group_key: "session:3".to_owned(),
        context: JudgeTurnContext {
            turn_id: 9,
            session_id: 3,
            asker: PromptAuthor::Person,
            user_prompt: "fix the parser and push it".to_owned(),
            final_answer: Some(said.to_owned()),
            missing_answer: None,
            last_words: None,
            tool_call_count: i32::try_from(calls.len()).unwrap_or(0),
            tool_error_count: 0,
            next_genuine_request_id: next.map(|_| 12),
            next_genuine_text: next.map(str::to_owned),
            next_genuine_at: next.map(|_| at() + Duration::minutes(2)),
            closed_at: at(),
            stopped: Stopped::default(),
        },
        evidence: TurnEvidence {
            exchange: Some(Exchange {
                turn_id: 9,
                message_by: next.map(|_| "operator".to_owned()),
                ..Exchange::default()
            }),
            receipts: Receipts::of(calls, calls.len()),
        },
    }
}

fn facts_of(turn: &Turn) -> (super::facts::Found, Funnel) {
    let mut funnel = Funnel::default();
    let found = found(turn, &mut funnel);
    (found, funnel)
}

#[test]
fn a_proven_shipment_teaches_the_fact_and_leaves_the_unknown_check_open() {
    let calls = [
        bash("git commit -qm x", "[main 1a2b3c4] x"),
        bash("./verify.sh", "fine"),
    ];
    let (found, funnel) = facts_of(&turn(&calls, "Committed and verified.", None));
    let taught: Vec<(&str, &str)> = found
        .examples
        .iter()
        .map(|e| (e.axis.as_str(), e.target.as_str()))
        .collect();
    assert_eq!(taught, vec![(SHIPMENT_HAPPENED, "true")]);
    let check = found.observations.iter().find(|o| o.axis == CHECK_HAPPENED);
    assert_eq!(
        check.map(|o| (o.state, o.value.clone())),
        Some((Seen::Unknown, None))
    );
    assert_eq!(funnel.unknown.values().sum::<usize>(), 1);
}

#[test]
fn an_example_never_holds_the_receipt_that_labelled_it() -> anyhow::Result<()> {
    let calls = [bash("git push", "   1a2b3c4..5d6e7f8  main -> main")];
    let turn = turn(&calls, "Done.", Some("thanks"));
    let (found, _) = facts_of(&turn);
    let example = found
        .examples
        .iter()
        .find(|e| e.axis == SHIPMENT_HAPPENED)
        .ok_or_else(|| anyhow::anyhow!("no example"))?;
    let ask = asked(&turn, Fact::Shipment);
    assert_eq!(ask["state"]["what_the_tools_show"]["shipment"], "not known");
    let text = ask.to_string();
    assert!(!text.contains("1a2b3c4"), "{text}");
    assert!(!text.contains("thanks"), "{text}");
    assert_eq!(example.variant, "turn_judge_stop_v1");
    assert_eq!(example.incumbent, None);
    assert_eq!((example.decided_at, example.available_at), (at(), at()));
    Ok(())
}

#[test]
fn a_turn_without_tools_is_counted_and_teaches_nothing() {
    let (found, funnel) = facts_of(&turn(&[], "The parser splits on spaces.", None));
    assert!(found.examples.is_empty());
    assert_eq!(found.observations.len(), 3);
    let count = funnel.settled.get(CHECK_HAPPENED).copied();
    assert_eq!(count.map(|c| c.settled_without_a_tool), Some(1));
}

#[test]
fn a_reaction_nobody_labelled_stays_open_and_a_missing_reply_is_its_own_state() {
    let reaction = |next: Option<&str>| {
        let (found, _) = facts_of(&turn(&[], "Done.", next));
        found
            .observations
            .into_iter()
            .find(|o| o.axis == REACTION)
            .map(|o| (o.state, o.value, o.detail["why_unknown"].clone()))
    };
    assert_eq!(
        reaction(Some("still broken")),
        Some((Seen::Unknown, None, "no_independent_label".into()))
    );
    assert_eq!(
        reaction(None),
        Some((Seen::Censored, None, "no_reply".into()))
    );
}

#[test]
fn a_reply_that_went_elsewhere_and_one_that_is_still_open_are_named() {
    let why = |next: Option<&str>, mark: fn(&mut Exchange)| {
        let mut turn = turn(&[], "Done.", next);
        if let Some(exchange) = turn.evidence.exchange.as_mut() {
            mark(exchange);
        }
        let (found, _) = facts_of(&turn);
        let reaction = found.observations.into_iter().find(|o| o.axis == REACTION);
        reaction.map(|o| (o.state, o.detail["why_unknown"].clone()))
    };
    assert_eq!(
        why(None, |exchange| exchange.reply_is_elsewhere = true),
        Some((
            Seen::Censored,
            "the_next_message_is_about_another_turn".into()
        ))
    );
    assert_eq!(
        why(Some("and tests"), |exchange| exchange.is_open = true),
        Some((
            Seen::Unknown,
            "nobody_knows_yet_what_the_message_answers".into()
        ))
    );
}

#[test]
fn a_turn_without_a_final_answer_teaches_no_fact() {
    let calls = [bash("git commit -qm x", "[main 1a2b3c4] x")];
    let mut cut = turn(&calls, "Committed.", None);
    assert!(!facts_of(&cut).0.examples.is_empty());
    cut.context.final_answer = None;
    assert!(facts_of(&cut).0.examples.is_empty());
}

#[test]
fn an_example_names_its_turn_and_holds_none_of_its_words() -> anyhow::Result<()> {
    let turn = turn(
        &[bash("cargo test", "ok")],
        "Every zebra test passes.",
        None,
    );
    let (found, _) = facts_of(&turn);
    let example = found
        .examples
        .iter()
        .find(|e| e.axis == CHECK_HAPPENED)
        .ok_or_else(|| anyhow::anyhow!("no example"))?;
    let ask = example.ask.clone().unwrap_or_default();
    assert_eq!(ask["origins"][0]["kind"], "judged_turn");
    assert_eq!(ask["origins"][0]["id"], turn.context.turn_id.to_string());
    let asked = asked(&turn, Fact::Check);
    assert!(asked.to_string().contains("zebra"));
    assert_eq!(
        ask["digest"],
        digest_of(&asked["state"], &asked["questions"])
    );
    assert!(!serde_json::to_string(example)?.contains("zebra"));
    assert!(example.features["text_length"].is_number());
    Ok(())
}

#[test]
fn an_example_names_the_turns_whose_words_a_short_request_brought() -> anyhow::Result<()> {
    let mut short = turn(&[bash("cargo test", "ok")], "Every test passes.", None);
    short.context.user_prompt = "yes".to_owned();
    if let Some(exchange) = short.evidence.exchange.as_mut() {
        exchange.earlier_turn_id = Some(7);
        exchange.earlier_request = Some("run the zebra tests".to_owned());
        exchange.before_turn_id = Some(8);
        exchange.answer_before = Some("All of them?".to_owned());
    }
    let (found, _) = facts_of(&short);
    let example = found
        .examples
        .first()
        .ok_or_else(|| anyhow::anyhow!("no example"))?;
    let ask = example.ask.clone().unwrap_or_default();
    assert_eq!(
        ask["origins"],
        serde_json::json!([
            origin_there("judged_turn", 9),
            origin_read("turn", 9, "yes"),
            origin_read("turn_answer", 9, "Every test passes."),
            origin_read("turn", 7, "run the zebra tests"),
            origin_read("turn_answer", 8, "All of them?"),
        ])
    );
    let check = found.observations.iter().find(|o| o.axis == CHECK_HAPPENED);
    let named = check.map(|o| o.detail["turns_before_it"].clone());
    assert_eq!(named, Some(serde_json::json!([7, 8])));
    Ok(())
}

#[test]
fn a_long_request_names_the_turns_its_numbers_were_compared_with() -> anyhow::Result<()> {
    let calls = [bash("git push", "   1a2b3c4..5d6e7f8  main -> main")];
    let mut long = turn(&calls, "Pushed 5d6e7f8.", Some("thanks"));
    long.context.user_prompt = format!("push it {}", "and say what changed ".repeat(20));
    let alone = facts_of(&long).0;
    if let Some(exchange) = long.evidence.exchange.as_mut() {
        exchange.earlier_turn_id = Some(7);
        exchange.earlier_request = Some("run the zebra tests".to_owned());
        exchange.before_turn_id = Some(8);
        exchange.answer_before = Some("Pushed 5d6e7f8.".to_owned());
    }
    let compared = facts_of(&long).0;
    let shipment = |found: &super::facts::Found| {
        let mut examples = found.examples.iter();
        let found = examples.find(|e| e.axis == SHIPMENT_HAPPENED).cloned();
        found.ok_or_else(|| anyhow::anyhow!("no example"))
    };
    let (alone, compared) = (shipment(&alone)?, shipment(&compared)?);
    let ask = |example: &crate::llm::decisions::learning::NewExample| {
        example.ask.clone().unwrap_or_default()
    };
    assert_eq!(ask(&alone)["digest"], ask(&compared)["digest"]);
    assert_eq!(ask(&alone)["origins"].as_array().map(Vec::len), Some(3));
    assert_eq!(
        ask(&compared)["origins"]
            .as_array()
            .map(|all| all[3..].to_vec()),
        Some(vec![
            origin_read("turn", 7, "run the zebra tests"),
            origin_read("turn_answer", 8, "Pushed 5d6e7f8."),
        ])
    );
    assert_eq!(alone.features["has_commit_first_seen"], 1.0);
    assert_eq!(compared.features["has_commit_first_seen"], 0.0);
    assert_eq!(compared.features["has_commit_seen_before"], 1.0);
    let written = serde_json::to_string(&compared)?;
    assert!(!written.contains("zebra") && !written.contains("5d6e7f8"));
    Ok(())
}
