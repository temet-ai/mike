use super::*;
use crate::llm::decisions::Answer as JevAnswer;

fn item() -> PendingVerdict {
    PendingVerdict {
        supplied_at: chrono::Utc::now(),
        source_revision: String::new(),
        item_id: 1,
        item_kind: "lesson".to_owned(),
        route: "injected".to_owned(),
        chance: Some(1.0),
        item_text: "Never nohup the proxy.".to_owned(),
        lesson_id: Some(3),
        thread_id: None,
        session_id: 5,
        session_uuid: uuid::Uuid::nil(),
        turn_id: 9,
        asker: PromptAuthor::Person,
        user_prompt: Some("deploy it".to_owned()),
        final_reply: Some("deployed through the script".to_owned()),
        tools_used: vec!["Bash".to_owned()],
        files_touched: vec!["scripts/start-proxy.sh".to_owned()],
        next_request_id: Some(41),
        next_message: Some("thanks".to_owned()),
        topic: None,
        supplied_tool_calls: Vec::new(),
        span: Vec::new(),
        thread_call: None,
        receipt: None,
    }
}

fn asked(acted: f64, situation: f64, corrects: f64) -> Asked {
    let noul = |p: f64| JevAnswer::Noul {
        noul: p,
        confidence: None,
    };
    Asked::answered(BTreeMap::from([
        (ACTED.to_owned(), noul(acted)),
        (SITUATION.to_owned(), noul(situation)),
        (CORRECTS.to_owned(), noul(corrects)),
    ]))
}

fn verdict_for(
    acted: f64,
    situation: f64,
    corrects: f64,
    next_message: bool,
) -> anyhow::Result<String> {
    match compose(&asked(acted, situation, corrects), next_message) {
        Some(Composed::Decided(answer, _)) => Ok(answer.verdict),
        other => anyhow::bail!("expected a verdict, got {other:?}"),
    }
}

fn unsure(acted: f64, situation: f64, corrects: f64) -> bool {
    compose(&asked(acted, situation, corrects), true) == Some(Composed::Unsure)
}

#[test]
fn compose_turn_that_never_met_the_situation_is_not_applicable() -> anyhow::Result<()> {
    assert_eq!(verdict_for(0.9, 0.1, 0.0, true)?, "not_applicable");
    assert_eq!(verdict_for(0.85, 0.12, 0.0, false)?, "not_applicable");
    assert_eq!(verdict_for(0.9, 0.49, 0.9, true)?, "not_applicable");
    assert_eq!(verdict_for(0.1, 0.2, 0.9, true)?, "not_applicable");
    assert_eq!(verdict_for(0.5, 0.2, 0.5, true)?, "not_applicable");
    Ok(())
}

#[test]
fn compose_acted_and_met_is_used_unless_the_next_message_corrects_it() -> anyhow::Result<()> {
    assert_eq!(verdict_for(0.9, 0.8, 0.1, true)?, "used");
    assert_eq!(verdict_for(0.9, 0.5, 0.0, true)?, "used");
    assert_eq!(verdict_for(0.9, 0.8, 0.9, true)?, "came_back");
    Ok(())
}

#[test]
fn compose_not_acted_and_met_is_ignored_unless_the_next_message_corrects_it() -> anyhow::Result<()>
{
    assert_eq!(verdict_for(0.1, 0.8, 0.1, true)?, "ignored");
    assert_eq!(verdict_for(0.1, 0.8, 0.8, true)?, "corrected_anyway");
    Ok(())
}

#[test]
fn compose_without_an_operator_next_message_never_gives_a_correction() -> anyhow::Result<()> {
    assert_eq!(verdict_for(0.9, 0.9, 0.95, false)?, "used");
    assert_eq!(verdict_for(0.1, 0.9, 0.95, false)?, "ignored");
    Ok(())
}

#[test]
fn compose_a_correction_about_something_else_leaves_the_verdict() -> anyhow::Result<()> {
    let mut corrected = item();
    corrected.next_message = Some("no, use the other branch".to_owned());
    assert!(has_next_message(&corrected));
    let asked = asked(0.9, 0.9, 0.1);
    match compose(&asked, has_next_message(&corrected)) {
        Some(Composed::Decided(answer, _)) => assert_eq!(answer.verdict, "used"),
        other => anyhow::bail!("expected used, got {other:?}"),
    }
    Ok(())
}

#[test]
fn has_next_message_is_false_without_text_the_operator_typed() {
    let mut pending = item();
    pending.next_message = None;
    assert!(!has_next_message(&pending));
    pending.next_message = Some("   ".to_owned());
    assert!(!has_next_message(&pending));
    assert_eq!(read_from(&pending), ["lesson:3", "turn:9"]);
    pending.next_message = Some("thanks".to_owned());
    assert!(has_next_message(&pending));
    assert_eq!(read_from(&pending), ["lesson:3", "turn:9", "request:41"]);
}

fn read_from(item: &PendingVerdict) -> Vec<String> {
    let sources = subject(item).trace.sources;
    let named = sources.iter().map(|one| format!("{}:{}", one.kind, one.id));
    named.collect()
}

#[test]
fn compose_probability_is_the_chance_of_the_chosen_verdict() {
    let answers = |acted, situation, corrects| Answers {
        acted,
        situation,
        corrects,
    };
    let (v, p) = verdict_of(answers(0.2, 0.75, Some(0.8))).unwrap_or(("none", 0.0));
    assert_eq!(v, "corrected_anyway");
    assert!((p - 0.75 * 0.8 * 0.8).abs() < 1e-9);
    let (v, p) = verdict_of(answers(0.9, 0.8, None)).unwrap_or(("none", 0.0));
    assert_eq!(v, "used");
    assert!((p - 0.9 * 0.8).abs() < 1e-9);
    let (v, p) = verdict_of(answers(0.9, 0.2, Some(0.9))).unwrap_or(("none", 0.0));
    assert_eq!(v, "not_applicable");
    assert!((p - 0.8).abs() < 1e-9);
}

#[test]
fn compose_middle_bands_write_no_verdict() {
    for acted in [0.31, 0.5, 0.69] {
        assert!(unsure(acted, 0.9, 0.1), "acted {acted}");
    }
    for corrects in [0.31, 0.5, 0.69] {
        assert!(unsure(0.9, 0.9, corrects), "corrects {corrects}");
        assert!(unsure(0.1, 0.9, corrects), "corrects {corrects}");
    }
}

#[test]
fn compose_band_edges_count_at_seven_tenths_three_tenths_and_one_half() -> anyhow::Result<()> {
    assert_eq!(verdict_for(0.7, 0.5, 0.3, true)?, "used");
    assert_eq!(verdict_for(0.3, 0.5, 0.3, true)?, "ignored");
    assert_eq!(verdict_for(0.7, 0.5, 0.7, true)?, "came_back");
    assert_eq!(verdict_for(0.3, 0.5, 0.7, true)?, "corrected_anyway");
    Ok(())
}

#[test]
fn compose_rationale_names_each_answer() -> anyhow::Result<()> {
    let Some(Composed::Decided(answer, _)) = compose(&asked(0.9, 0.8, 0.1), false) else {
        anyhow::bail!("expected a verdict");
    };
    assert_eq!(
        answer.rationale,
        "situation met 0.80, acted on memory 0.90, no next message, so used (probability 0.72)"
    );
    Ok(())
}

#[test]
fn compose_failed_or_incomplete_answer_gives_the_model_path() {
    assert!(compose(&Asked::failed_with("timeout"), true).is_none());
    let partial = Asked::answered(BTreeMap::from([
        (
            ACTED.to_owned(),
            JevAnswer::Noul {
                noul: 0.9,
                confidence: None,
            },
        ),
        (
            SITUATION.to_owned(),
            JevAnswer::Noul {
                noul: 0.9,
                confidence: None,
            },
        ),
    ]));
    assert!(compose(&partial, true).is_none());
    assert!(compose(&partial, false).is_some());
}

#[test]
fn state_carries_the_turn_facts_the_model_prompt_carries() {
    let value = state(&item());
    assert_eq!(value["memory"]["text"], "Never nohup the proxy.");
    assert!(value["memory"].get("kind").is_none());
    assert!(value["memory"].get("route").is_none());
    assert_eq!(value["tools_used"][0], "Bash");
    assert_eq!(value["final_reply"], "deployed through the script");
    assert!(
        !value.to_string().contains("reaction"),
        "what the turn judge said is not evidence"
    );
    let asked = questions(PromptAuthor::Person);
    assert_eq!(
        asked.keys().map(String::as_str).collect::<Vec<_>>(),
        vec![ACTED, CORRECTS, SITUATION]
    );
    assert!(!asked.contains_key("subject_matches"));
}

#[test]
fn memory_text_drops_the_keeper_wrapper_and_the_thread_and_entry_tags() {
    let card = "<system-reminder source=\"memory-keeper\">\n[keeper:ab12cd]\nOpen work threads this prompt may refer to:\n- alpha (implementing): alpha goal [thread:alpha]\nNext up: x [entry:12]\n</system-reminder>";
    assert_eq!(
        memory_text(card),
        "Open work threads this prompt may refer to:\n- alpha (implementing): alpha goal\nNext up: x"
    );
}

#[test]
fn memory_text_drops_the_peer_mail_envelope_and_keeps_the_body() {
    assert_eq!(
        memory_text("Mail from worker-2 (session abc): never nohup the proxy"),
        "never nohup the proxy"
    );
    assert_eq!(
        memory_text("<channel source=\"mike\" kind=\"x\">use the script</channel>"),
        "use the script"
    );
}

#[test]
fn state_sends_the_operator_fields_as_typed_and_the_memory_without_machine_tags() {
    let mut pending = item();
    pending.item_text =
        "<system-reminder source=\"memory-keeper\">\n[keeper:ab]\ncard [thread:a]\n</system-reminder>"
            .to_owned();
    let value = state(&pending);
    assert_eq!(value["memory"]["text"], "card");
    assert_eq!(value["operator_prompt"], "deploy it");
    assert_eq!(value["operator_next_message"], "thanks");
}

#[test]
fn launcher_turn_is_asked_about_the_programs_prompts_kept_whole() {
    let mut pending = item();
    pending.asker = PromptAuthor::Launcher;
    pending.user_prompt = Some("/build 3".to_owned());
    pending.next_message = Some("/commit".to_owned());
    let value = state(&pending);
    assert_eq!(value["program_prompt"], "/build 3");
    assert_eq!(value["program_next_message"], "/commit");
    assert!(value.get("operator_prompt").is_none());
    assert!(value.get("operator_next_message").is_none());
    assert!(has_next_message(&pending));
    let asked = questions(PromptAuthor::Launcher);
    assert_eq!(
        asked.keys().collect::<Vec<_>>(),
        questions(PromptAuthor::Person).keys().collect::<Vec<_>>()
    );
    assert!(format!("{:?}", asked[CORRECTS]).contains("program_next_message"));
    assert_eq!(question_set(PromptAuthor::Launcher), PROGRAM_QUESTION_SET);
    assert_eq!(question_set(PromptAuthor::Person), QUESTION_SET);
}

fn machine_turn(id: i64, reply: &str, calls: &[&str]) -> SpanTurn {
    SpanTurn {
        turn_id: id,
        opened_by: Some("machine".to_owned()),
        opening: format!("mail {id}"),
        final_reply: reply.to_owned(),
        files: Vec::new(),
        tool_calls: calls.iter().map(|c| (*c).to_owned()).collect(),
    }
}

#[test]
fn state_carries_the_machine_turns_after_the_supplied_turn_in_order() {
    let mut pending = item();
    pending.supplied_tool_calls = vec!["Bash scripts/start-proxy.sh".to_owned()];
    pending.span = vec![
        machine_turn(10, "merged PR #273", &["Bash gh pr merge 273 --squash"]),
        machine_turn(11, "worktree removed", &["Bash git worktree remove ui"]),
    ];
    let value = state(&pending);
    assert_eq!(QUESTION_SET, "supply_verdict_v6");
    assert_eq!(
        value["supplied_turn_tool_calls"][0],
        "Bash scripts/start-proxy.sh"
    );
    let after = &value["machine_turns_after"];
    assert_eq!(after["turns"][0]["turn"], "1 of 2");
    assert_eq!(after["turns"][0]["final_reply"], "merged PR #273");
    assert_eq!(
        after["turns"][0]["tool_calls"][0],
        "Bash gh pr merge 273 --squash"
    );
    assert_eq!(after["turns"][1]["turn"], "2 of 2");
    assert_eq!(after["next_message_follows"], "machine turn 2 of 2");
    assert_eq!(after["left_out"], 0);
    assert!(
        format!("{:?}", questions(PromptAuthor::Person)[ACTED]).contains("machine_turns_after")
    );
}

#[test]
fn state_keeps_the_first_nine_and_the_last_machine_turn_and_1kb_of_calls() {
    let mut pending = item();
    let calls: Vec<String> = (0..40)
        .map(|i| format!("Bash {}", "x".repeat(60 + i)))
        .collect();
    pending.span = (0..14)
        .map(|i| SpanTurn {
            tool_calls: calls.clone(),
            ..machine_turn(i, &format!("reply {i}"), &[])
        })
        .collect();
    let value = state(&pending);
    let turns = value["machine_turns_after"]["turns"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(turns.len(), 10);
    assert_eq!(turns[8]["turn"], "9 of 14");
    assert_eq!(turns[9]["turn"], "14 of 14");
    assert_eq!(value["machine_turns_after"]["left_out"], 4);
    let lines: Vec<String> = turns[0]["tool_calls"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|l| l.as_str().map(str::to_owned))
        .collect();
    let bytes: usize = lines.iter().map(|l| l.len() + 1).sum();
    assert!(bytes <= 1024 + 40, "{bytes}");
    assert!(
        lines
            .last()
            .is_some_and(|l| l.ends_with("more calls left out]"))
    );
}

#[test]
fn situation_is_met_in_the_same_words_before_and_after_the_judges_wording_is_unchanged() {
    assert_eq!(QUESTION_SET, "supply_verdict_v6");
    assert_eq!(MET_AT, 0.5);
    let asked =
        serde_json::to_value(&questions(PromptAuthor::Person)[SITUATION]).unwrap_or_default();
    assert_eq!(
        asked,
        json!({
            "type": "noul",
            "instructions": "Did this turn meet the situation `memory.text` is about: did the turn or the machine turns after it do, or set out to do, the thing the memory governs? A turn that never came near that action, file or decision did not meet it, even when it did nothing the memory forbids.",
            "criteria": {
                "true": "The turn did, or set out to do, the action, file or decision the memory governs.",
                "false": "The turn never came near the action, file or decision the memory governs.",
            },
        })
    );
}
