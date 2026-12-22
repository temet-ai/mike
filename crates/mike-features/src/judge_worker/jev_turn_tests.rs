use super::{Words, facts_of, legacy_verdict, two_axis_verdict, with_jev_cost};
use crate::analysis::judge::input_v2::JudgeTurnContext;
use crate::analysis::judge::jev::{Composed, JevVerdict, question_set};
use crate::analysis::judge::two_axis::{Delivery, Reaction};
use crate::analysis::judge::{EvidenceQuality, JudgeLabel};
use crate::judge_worker::v2_judge::asker_of;
use crate::llm::CallUsage;
use crate::llm::decisions::point::Asked;
use crate::wire::genuine::PromptAuthor;

fn composed() -> Composed {
    Composed {
        label: JudgeLabel::Accepted,
        reaction: Reaction::Accepted,
        delivery: Delivery::Delivered,
        confidence: 0.9,
        evidence: EvidenceQuality::Verified,
    }
}

fn context(next: Option<&str>) -> JudgeTurnContext {
    JudgeTurnContext {
        turn_id: 5,
        session_id: 6,
        asker: PromptAuthor::Person,
        user_prompt: "fix it".to_owned(),
        final_assistant_text: "fixed, tests pass".to_owned(),
        text_cut_at: 0,
        tool_call_count: 4,
        tool_error_count: 1,
        next_genuine_request_id: None,
        next_genuine_text: next.map(str::to_owned),
        next_genuine_at: None,
        closed_at: chrono::Utc::now(),
    }
}

#[test]
fn two_axis_verdict_without_words_carries_the_code_summary_and_no_unmet_ask() {
    let v = two_axis_verdict(&composed(), None);
    assert_eq!(v.reaction, Reaction::Accepted);
    assert_eq!(v.delivery, Delivery::Delivered);
    assert!(v.rationale.contains("decided in code"));
    assert!(v.unmet_ask.is_empty());
}

#[test]
fn legacy_verdict_takes_the_old_models_words_when_given() {
    let words = Words {
        rationale: "the operator asked for X and got Y".to_owned(),
        unmet_ask: "X".to_owned(),
    };
    let v = legacy_verdict(&composed(), Some(words));
    assert_eq!(v.label, JudgeLabel::Accepted);
    assert_eq!(v.unmet_ask, "X");
    assert!((v.confidence - 0.9).abs() < 1e-6);
}

#[test]
fn facts_of_reads_the_next_message_only_when_one_exists() {
    let with = context(Some("thanks"));
    assert_eq!(facts_of(&with).next_message, Some("thanks"));
    let without = context(None);
    assert_eq!(facts_of(&without).next_message, None);
    assert_eq!(facts_of(&without).session_id, Some(6));
}

fn jev_costing(cost_usd: Option<f64>) -> JevVerdict {
    JevVerdict {
        composed: composed(),
        asked: Asked {
            cost_usd,
            ..Asked::default()
        },
    }
}

#[test]
fn with_jev_cost_and_no_text_call_takes_the_jev_cost() {
    let usage = with_jev_cost(CallUsage::default(), &jev_costing(Some(0.000_07)));
    assert_eq!(usage.cost_usd, Some(0.000_07));
    assert_eq!(usage.prompt_tokens, None);
}

#[test]
fn with_jev_cost_and_a_priced_text_call_sums_both() {
    let text = CallUsage {
        cost_usd: Some(0.002),
        prompt_tokens: Some(900),
        ..CallUsage::default()
    };
    let usage = with_jev_cost(text, &jev_costing(Some(0.000_5)));
    assert!(usage.cost_usd.is_some_and(|c| (c - 0.0025).abs() < 1e-12));
    assert_eq!(usage.prompt_tokens, Some(900));
}

#[test]
fn with_jev_cost_and_an_unpriced_cli_text_call_keeps_the_jev_cost_and_the_cli_tokens() {
    let cli = CallUsage {
        generation_id: Some("cli-session".to_owned()),
        prompt_tokens: Some(4_000),
        completion_tokens: Some(300),
        ..CallUsage::default()
    };
    let usage = with_jev_cost(cli, &jev_costing(Some(0.000_07)));
    assert_eq!(usage.cost_usd, Some(0.000_07));
    assert_eq!(usage.generation_id.as_deref(), Some("cli-session"));
    assert_eq!(usage.completion_tokens, Some(300));
}

#[test]
fn with_jev_cost_and_no_reported_price_stays_unpriced() {
    let usage = with_jev_cost(CallUsage::default(), &jev_costing(None));
    assert_eq!(usage.cost_usd, None);
}

#[test]
fn facts_of_a_launcher_turn_asks_as_the_program() {
    let mut turn = context(Some("TemeT: CI check rust failed"));
    assert!(!facts_of(&turn).asked_by_a_program());
    turn.asker = PromptAuthor::Launcher;
    let facts = facts_of(&turn);
    assert!(facts.asked_by_a_program());
    assert_eq!(question_set(&facts), "turn_judge_program_v1");
}

#[test]
fn asker_of_reads_the_launcher_kind_and_nothing_else_as_a_program() {
    assert_eq!(asker_of("launcher"), PromptAuthor::Launcher);
    assert_eq!(asker_of("genuine"), PromptAuthor::Person);
}
