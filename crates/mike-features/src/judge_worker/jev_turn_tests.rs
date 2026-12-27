use std::time::Duration;

use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{Words, facts_of, legacy_verdict, two_axis_verdict, with_jev_cost};
use crate::analysis::judge::evidence::NOT_READ;
use crate::analysis::judge::input_v2::{JudgeTurnContext, Stopped};
use crate::analysis::judge::jev::questions::{DELIVERY, FINDS_FAULT, REACTION};
use crate::analysis::judge::jev::{
    Axes, Composed, FactAxis, JevVerdict, POINT, QUESTION_SET, stop_set,
};
use crate::analysis::judge::two_axis::{Delivery, Reaction};
use crate::analysis::judge::{EvidenceQuality, JudgeLabel};
use crate::judge_worker::live_judge::{LiveJudge, judge_and_promote};
use crate::judge_worker::live_shared::LiveJudgeShared;
use crate::judge_worker::ownership_test_support::{Fixture, breaker};
use crate::judge_worker::turn_sweep::reserve_claim_batch;
use crate::judge_worker::v2_judge::asker_of;
use crate::llm::CallUsage;
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::typed_stub;
use crate::local_judge::{LocalAnswerSettings, LocalJudge};
use crate::parts::PartSettings as _;
use crate::settings::meta_decisions::DEFAULT_LOCAL_MODEL;
use crate::wire::genuine::PromptAuthor;

const NOT_CLAIMED: FactAxis = FactAxis {
    claimed_at: 0.5,
    claimed: Some(0.1),
    happened: None,
    estimated: None,
};

fn composed() -> Composed {
    Composed {
        label: JudgeLabel::Accepted,
        reaction: Reaction::Accepted,
        delivery: Delivery::Delivered,
        confidence: 0.9,
        evidence: EvidenceQuality::Verified,
        axes: Axes {
            delivery_confidence: 0.9,
            shipment: NOT_CLAIMED,
            check: NOT_CLAIMED,
        },
    }
}

fn context(next: Option<&str>) -> JudgeTurnContext {
    JudgeTurnContext {
        turn_id: 5,
        session_id: 6,
        asker: PromptAuthor::Person,
        user_prompt: "fix it".to_owned(),
        final_answer: Some("fixed, tests pass".to_owned()),
        missing_answer: None,
        last_words: None,
        tool_call_count: 4,
        tool_error_count: 1,
        next_genuine_request_id: None,
        next_genuine_text: next.map(str::to_owned),
        next_genuine_at: None,
        closed_at: chrono::Utc::now(),
        stopped: Stopped::default(),
    }
}

#[test]
fn two_axis_verdict_without_words_carries_the_code_summary_and_no_unmet_ask() {
    let v = two_axis_verdict(&composed(), None);
    let axes = (v.reaction, v.delivery);
    assert_eq!(axes, (Reaction::Accepted, Delivery::Delivered));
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
    assert_eq!(facts_of(&with, &NOT_READ).next_message, Some("thanks"));
    let without = context(None);
    assert_eq!(facts_of(&without, &NOT_READ).next_message, None);
    assert_eq!(facts_of(&without, &NOT_READ).session_id, Some(6));
}

fn jev_costing(cost_usd: Option<f64>) -> JevVerdict {
    JevVerdict {
        turn_id: 5,
        composed: composed(),
        asked: Asked {
            cost_usd,
            ..Asked::default()
        },
        stop: None,
        by_receipts: None,
        read_with: std::collections::BTreeMap::new(),
        local: None,
    }
}

#[test]
fn with_jev_cost_and_no_text_call_takes_the_jev_cost() {
    let usage = with_jev_cost(CallUsage::default(), &jev_costing(Some(0.000_07)));
    assert_eq!(usage.cost_usd, Some(0.000_07));
    assert_eq!(usage.prompt_tokens, None);
}

#[test]
fn with_jev_cost_counts_the_ask_about_the_stop_as_well() {
    let mut both = jev_costing(Some(0.000_07));
    both.stop = Some(jev_costing(Some(0.000_03)).asked);
    let usage = with_jev_cost(CallUsage::default(), &both);
    assert!(usage.cost_usd.is_some_and(|c| (c - 0.0001).abs() < 1e-12));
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
    assert!(!facts_of(&turn, &NOT_READ).asked_by_a_program());
    turn.asker = PromptAuthor::Launcher;
    let facts = facts_of(&turn, &NOT_READ);
    assert!(facts.asked_by_a_program());
    assert_eq!(stop_set(&facts), "turn_judge_stop_program_v1");
}

#[test]
fn asker_of_reads_the_launcher_kind_and_nothing_else_as_a_program() {
    assert_eq!(asker_of("launcher"), PromptAuthor::Launcher);
    assert_eq!(asker_of("genuine"), PromptAuthor::Person);
}

const ACCEPTED: &str = "accepted";
pub const REDIRECTED: &str = "redirected";
const DELIVERED: &str = "delivered";
pub const NEARLY_A_FAULT: (&str, f64) = (FINDS_FAULT, 0.3);

fn jev_reply(asked: &Value, said: &[(&str, f64)]) -> Value {
    let chosen = |options: &[&str], otherwise: &str| {
        let (option, share) = said
            .iter()
            .find(|(option, _)| options.contains(option))
            .map_or((otherwise, 0.9), |(option, share)| (*option, *share));
        json!({"type": "choice", "choice": option, "probabilities": {option: share}})
    };
    let answers: serde_json::Map<String, Value> = asked["questions"]
        .as_object()
        .into_iter()
        .flat_map(|questions| questions.keys().cloned())
        .map(|key| {
            let answer = match key.as_str() {
                REACTION => chosen(&[ACCEPTED, REDIRECTED], "unclear"),
                DELIVERY => chosen(&[DELIVERED], "none"),
                _ => {
                    let noul = said
                        .iter()
                        .find(|(k, _)| *k == key)
                        .map_or(0.05, |(_, p)| *p);
                    json!({"type": "noul", "noul": noul})
                }
            };
            (key, answer)
        })
        .collect();
    json!({
        "model": "small-1",
        "answers": answers,
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    })
}

pub async fn jev_server(said: &[(&str, f64)]) -> MockServer {
    let server = MockServer::start().await;
    let said: Vec<(String, f64)> = said
        .iter()
        .map(|(what, share)| ((*what).to_owned(), *share))
        .collect();
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
        .respond_with(move |request: &wiremock::Request| {
            let asked = request.body_json::<Value>().unwrap_or_default();
            let said: Vec<(&str, f64)> = said.iter().map(|(k, p)| (k.as_str(), *p)).collect();
            ResponseTemplate::new(200).set_body_json(jev_reply(&asked, &said))
        })
        .mount(&server)
        .await;
    server
}

pub async fn answer_with_the_last_turn(f: &Fixture) -> anyhow::Result<[i64; 3]> {
    let [disagreed, agreed, failed, next] = f.turns[..] else {
        anyhow::bail!("the fixture seeds four turns");
    };
    let judged = [disagreed, agreed, failed];
    sqlx::query(
        "UPDATE memory.operator_turns SET user_prompt = 'Now add the backoff too.' WHERE id = $1",
    )
    .bind(next)
    .execute(f.persist.pool())
    .await?;
    let answered = sqlx::query(
        "UPDATE memory.turn_facts f
            SET next_state = 'resolved', next_genuine_turn_id = n.id,
                next_genuine_request_id = n.start_request_id, next_genuine_at = n.created_at
           FROM memory.operator_turns n
          WHERE f.operator_turn_id = ANY($1) AND n.id = $2",
    )
    .bind(judged)
    .bind(next)
    .execute(f.persist.pool())
    .await?;
    anyhow::ensure!(answered.rows_affected() == 3, "the judged turns have facts");
    Ok(judged)
}

#[derive(Debug, sqlx::FromRow)]
struct StoredVerdict {
    reaction: String,
    delivery: String,
    rationale: String,
    corrected_by: Option<String>,
}

#[derive(Debug, PartialEq, sqlx::FromRow)]
struct StoredLabel {
    label: String,
    label_source: String,
    evidence: Value,
}

async fn stored(f: &Fixture, turn: i64) -> anyhow::Result<(StoredVerdict, Vec<StoredLabel>)> {
    let verdict = sqlx::query_as(
        "SELECT reaction, delivery, rationale, corrected_by FROM memory.turn_verdicts
          WHERE operator_turn_id = $1 AND mode = 'live'",
    )
    .bind(turn)
    .fetch_one(f.persist.pool())
    .await?;
    let labels = sqlx::query_as(
        "SELECT o.label, o.label_source, o.evidence
           FROM decisions.outcomes o JOIN decisions.records r ON r.id = o.record_id
          WHERE r.point = $1 AND r.operator_turn_id = $2",
    )
    .bind(POINT)
    .bind(turn)
    .fetch_all(f.persist.pool())
    .await?;
    Ok((verdict, labels))
}

async fn judged(
    f: &Fixture,
    turn: i64,
    jev_says: &[(&str, f64)],
) -> anyhow::Result<(StoredVerdict, Vec<StoredLabel>)> {
    judged_beside(f, turn, jev_says, None).await
}

async fn judged_beside(
    f: &Fixture,
    turn: i64,
    jev_says: &[(&str, f64)],
    local: Option<LocalJudge>,
) -> anyhow::Result<(StoredVerdict, Vec<StoredLabel>)> {
    let server = jev_server(jev_says).await;
    let decider = Decider::with_mode(
        &f.persist,
        &typed_stub::overlay(&server.uri()),
        POINT,
        DecisionMode::On,
    );
    let shared = LiveJudgeShared::default();
    let judge = LiveJudge {
        jev: Some(decider),
        local,
        ..f.judge(&f.persist, &shared)
    };
    let reservation = reserve_claim_batch(&f.llm, false, 1)
        .map_err(|delay| anyhow::anyhow!("test reservation deferred: {delay:?}"))?;
    let run = judge_and_promote(&judge, &reservation, &mut breaker(), &[turn]).await;
    anyhow::ensure!(run.promoted == 1, "the verdict was not stored");
    stored(f, turn).await
}

fn label(label: &str, evidence: Value) -> StoredLabel {
    StoredLabel {
        label: label.to_owned(),
        label_source: "sonnet_rejudge".to_owned(),
        evidence,
    }
}

#[tokio::test]
async fn unsure_jev_answer_keeps_the_second_judges_reaction_as_its_label() -> anyhow::Result<()> {
    let Some(f) = Fixture::single_worker(4).await? else {
        return Ok(());
    };
    let [disagreed, agreed, failed] = answer_with_the_last_turn(&f).await?;
    f.model.release();

    let (verdict, labels) = judged(
        &f,
        disagreed,
        &[(REDIRECTED, 0.55), (DELIVERED, 0.9), NEARLY_A_FAULT],
    )
    .await?;
    assert_eq!(verdict.reaction, "redirected");
    assert_eq!(verdict.delivery, "delivered");
    assert_eq!(verdict.rationale, "The requested retry was implemented.");
    let evidence = json!({
        "operator_turn_id": disagreed, "model": "test-model",
        "reaction": "accepted", "delivery": "delivered",
        "jev_reaction": "redirected", "jev_delivery": "delivered",
    });
    assert_eq!(labels, [label("wrong", evidence)]);

    let (verdict, labels) = judged(&f, agreed, &[(ACCEPTED, 0.6), NEARLY_A_FAULT]).await?;
    assert_eq!(verdict.reaction, "accepted");
    let evidence = json!({
        "operator_turn_id": agreed, "model": "test-model",
        "reaction": "accepted", "delivery": "delivered",
        "jev_reaction": "accepted", "jev_delivery": "none",
    });
    assert_eq!(labels, [label("right", evidence)]);

    f.model.status(400);
    let (verdict, labels) = judged(&f, failed, &[(REDIRECTED, 0.55), NEARLY_A_FAULT]).await?;
    assert_eq!(verdict.reaction, "redirected");
    assert_eq!(labels, []);
    assert_eq!(f.model.calls(), 3);
    f.cleanup().await
}

async fn local_model(yes: f64, delay: Duration) -> MockServer {
    let server = MockServer::start().await;
    let likely = json!([
        {"token": "yes", "logprob": yes.ln()},
        {"token": "no", "logprob": (1.0 - yes).ln()},
    ]);
    let reply = json!({
        "model": "small-1",
        "choices": [{"logprobs": {"content": [{"top_logprobs": likely}]}}],
    });
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(reply)
                .set_delay(delay),
        )
        .mount(&server)
        .await;
    server
}

fn local_judge(server: &MockServer, answer_within: Duration) -> Option<LocalJudge> {
    let settings = LocalAnswerSettings {
        url: server.uri(),
        model: "small-1".to_owned(),
        ..LocalAnswerSettings::of_rows(&Default::default())
    };
    LocalJudge::over(settings, answer_within)
}

async fn kept(f: &Fixture, turn: i64) -> anyhow::Result<(Value, Vec<bool>)> {
    let composed = sqlx::query_scalar(
        "SELECT composed FROM decisions.records
          WHERE point = $1 AND operator_turn_id = $2 AND question_set = $3",
    )
    .bind(POINT)
    .bind(turn)
    .bind(QUESTION_SET)
    .fetch_one(f.persist.pool())
    .await?;
    let said = sqlx::query_scalar(
        "SELECT a.yes FROM decisions.local_answers a JOIN decisions.records r ON r.id = a.record_id
          WHERE r.operator_turn_id = $1",
    )
    .bind(turn)
    .fetch_all(f.persist.pool())
    .await?;
    Ok((composed, said))
}

#[tokio::test]
async fn the_local_model_decides_corrected_and_jev_decides_it_when_no_answer_comes()
-> anyhow::Result<()> {
    let Some(f) = Fixture::single_worker(4).await? else {
        return Ok(());
    };
    let [corrected, fine, unanswered] = answer_with_the_last_turn(&f).await?;
    let soon = Duration::from_secs(30);
    let jev_accepts = [(ACCEPTED, 0.9), (DELIVERED, 0.9)];
    let jev_corrects = [(FINDS_FAULT, 0.9), (ACCEPTED, 0.8)];

    let yes = local_model(0.8, Duration::ZERO).await;
    let (verdict, _) = judged_beside(&f, corrected, &jev_accepts, local_judge(&yes, soon)).await?;
    assert_eq!(verdict.reaction, "corrected");
    assert_eq!(verdict.delivery, "delivered");
    assert_eq!(verdict.corrected_by.as_deref(), Some("small-1"));
    let rationale = &verdict.rationale;
    assert!(rationale.contains("small-1"), "{rationale}");
    let (composed, said) = kept(&f, corrected).await?;
    assert_eq!(composed["verdict"]["reaction"], "accepted");
    assert_eq!(composed["verdict"]["delivery"], "delivered");
    assert_eq!(composed["live"]["reaction"], "corrected");
    assert_eq!(composed["live"]["corrected_by"], "small-1");
    let share = composed["read_with"]["corrected"].as_f64();
    assert!(share.is_some_and(|share| (share - 0.8).abs() < 1e-6));
    assert_eq!(said, [true]);

    let no = local_model(0.3, Duration::ZERO).await;
    let (verdict, _) = judged_beside(&f, fine, &jev_corrects, local_judge(&no, soon)).await?;
    assert_eq!(verdict.reaction, "accepted");
    let (composed, said) = kept(&f, fine).await?;
    assert_eq!(composed["verdict"]["reaction"], "corrected");
    assert_eq!(said, [false]);

    let slow = local_model(0.1, Duration::from_secs(60)).await;
    let local = local_judge(&slow, Duration::from_millis(20));
    let (verdict, _) = judged_beside(&f, unanswered, &jev_corrects, local).await?;
    assert_eq!(verdict.reaction, "corrected");
    assert_eq!(
        verdict.corrected_by.as_deref(),
        Some(format!("local/{DEFAULT_LOCAL_MODEL}").as_str())
    );
    let (composed, said) = kept(&f, unanswered).await?;
    assert_eq!(composed.get("live"), None);
    assert_eq!(said, [] as [bool; 0]);
    f.cleanup().await
}

#[tokio::test]
async fn a_programs_turn_is_not_sent_to_the_local_model() {
    let server = local_model(0.8, Duration::ZERO).await;
    let judge = local_judge(&server, Duration::from_secs(30));
    let mut turn = context(Some("TemeT: CI check rust failed"));
    turn.asker = PromptAuthor::Launcher;
    let said = super::said_by_the_local_model(judge.as_ref(), &facts_of(&turn, &NOT_READ)).await;
    assert_eq!(said, None);
    let nothing_said_next = context(None);
    let said =
        super::said_by_the_local_model(judge.as_ref(), &facts_of(&nothing_said_next, &NOT_READ))
            .await;
    assert_eq!(said, None);
    assert!(
        server
            .received_requests()
            .await
            .is_some_and(|asked| asked.is_empty())
    );
}
