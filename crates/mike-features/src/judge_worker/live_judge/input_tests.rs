use serde_json::{Map, Value, json};
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::process_input;
use crate::analysis::judge::jev::POINT;
use crate::judge_worker::jev_turn::jev_turn_tests::answer_with_the_last_turn;
use crate::judge_worker::live_judge::{LiveJudge, judge_and_promote};
use crate::judge_worker::live_shared::LiveJudgeShared;
use crate::judge_worker::ownership_test_support::{Fixture, breaker};
use crate::judge_worker::rejudge::drain;
use crate::judge_worker::turn_sweep::reserve_claim_batch;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::settings::SettingsOverlay;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::operator_turns::eligibility::NOTHING_TO_JUDGE;
use crate::store::persistence::scoped_work::inputs::Completion;

const SHEETS: &str = "/v1/systemone";
const TOO_LONG: usize = 30_000;

fn answers_to(asked: &Value) -> Value {
    let questions = asked["questions"].as_object();
    let answers: Map<String, Value> = questions
        .into_iter()
        .flatten()
        .map(|(key, question)| {
            let said = match key.as_str() {
                "reaction" => json!({"probabilities": {"accepted": 0.95, "unclear": 0.05}}),
                "delivery" => json!({"probabilities": {"delivered": 0.95, "none": 0.05}}),
                _ => json!({"noul": 0.05}),
            };
            assert!(question["type"].is_string());
            (key.clone(), said)
        })
        .collect();
    json!({"model": "small-1", "answers": answers, "usage": {"input_tokens": 10}})
}

async fn answers(server: &MockServer) {
    Mock::given(path(SHEETS))
        .respond_with(|request: &wiremock::Request| {
            let asked = request.body_json::<Value>().unwrap_or_default();
            ResponseTemplate::new(200).set_body_json(answers_to(&asked))
        })
        .mount(server)
        .await;
}

async fn sent(server: &MockServer) -> usize {
    server.received_requests().await.unwrap_or_default().len()
}

fn our_model(persist: &PersistHandle, server: &MockServer) -> Decider {
    let overlay = SettingsOverlay {
        decisions_local_url: server.uri(),
        decisions_local_model: "small-1".to_owned(),
        ..SettingsOverlay::default()
    };
    Decider::with_mode(persist, &overlay, POINT, DecisionMode::On)
}

async fn writes(f: &Fixture, turn: i64, prompt: &str) -> anyhow::Result<()> {
    sqlx::query("UPDATE memory.operator_turns SET user_prompt = $2 WHERE id = $1")
        .bind(turn)
        .bind(prompt)
        .execute(f.persist.pool())
        .await?;
    Ok(())
}

async fn refusals(f: &Fixture, turn: i64) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT question_set FROM decisions.records
          WHERE point = $1 AND operator_turn_id = $2 AND error LIKE '%nothing was sent'
          ORDER BY id",
    )
    .bind(POINT)
    .bind(turn)
    .fetch_all(f.persist.pool())
    .await?)
}

async fn failure_of(f: &Fixture, turn: i64) -> anyhow::Result<Option<String>> {
    Ok(
        sqlx::query_scalar("SELECT judge_failure_reason FROM memory.operator_turns WHERE id = $1")
            .bind(turn)
            .fetch_one(f.persist.pool())
            .await?,
    )
}

#[tokio::test]
async fn a_turn_too_long_for_our_model_ends_until_its_facts_change_and_holds_up_no_other()
-> anyhow::Result<()> {
    let Some(f) = Fixture::single_worker(4).await? else {
        return Ok(());
    };
    let [replied, small, long] = answer_with_the_last_turn(&f).await?;
    let next = f.turns[3];
    let server = MockServer::start().await;
    answers(&server).await;
    let shared = LiveJudgeShared::default();
    let judge = LiveJudge {
        jev: Some(our_model(&f.persist, &server)),
        ..f.judge(&f.persist, &shared)
    };
    let whole = "a".repeat(TOO_LONG);

    writes(&f, next, &whole).await?;
    let ended = process_input(&judge, replied).await?;
    assert!(matches!(ended, Completion::Ended("too_long")), "{ended:?}");
    assert_eq!(refusals(&f, replied).await?, ["turn_judge_v5"]);
    assert_eq!(sent(&server).await, 1, "only the stop was short enough");
    assert_eq!(f.verdict_count().await?, 0, "no verdict is made up");

    writes(&f, next, "Now add the backoff too.").await?;
    let judged = process_input(&judge, replied).await?;
    assert!(
        matches!(judged, Completion::Accepted("verdict", _)),
        "{judged:?}"
    );

    writes(&f, long, &whole).await?;
    let before = sent(&server).await;
    let ended = process_input(&judge, long).await?;
    assert!(matches!(ended, Completion::Ended("too_long")), "{ended:?}");
    assert_eq!(refusals(&f, long).await?, ["turn_judge_stop_v1"]);
    assert_eq!(sent(&server).await, before);
    assert_eq!(failure_of(&f, long).await?, None);

    let reservation = reserve_claim_batch(&f.llm, false, 2)
        .map_err(|delay| anyhow::anyhow!("test reservation deferred: {delay:?}"))?;
    let run = judge_and_promote(&judge, &reservation, &mut breaker(), &[long, small]).await;
    assert_eq!((run.promoted, run.stopped), (1, false));

    f.create_history(10).await?;
    assert_eq!(drain(&judge, &mut breaker(), true).await, 0);
    let asked_once_more = refusals(&f, long).await?.len();
    assert_eq!(asked_once_more, 3, "one for each path that met the turn");
    assert_eq!(drain(&judge, &mut breaker(), true).await, 0);
    assert_eq!(refusals(&f, long).await?.len(), asked_once_more);

    writes(&f, long, "Please implement the other retry").await?;
    server.reset().await;
    Mock::given(path(SHEETS))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let waits = process_input(&judge, long).await?;
    assert!(
        matches!(waits, Completion::Wait("admission", 60)),
        "{waits:?}"
    );
    f.cleanup().await
}

async fn is_queued(f: &Fixture, turn: i64) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT judge_queued_at IS NOT NULL FROM memory.operator_turns WHERE id = $1",
    )
    .bind(turn)
    .fetch_one(f.persist.pool())
    .await?)
}

#[tokio::test]
async fn a_turn_with_no_answer_and_no_reply_is_recorded_and_leaves_the_queue() -> anyhow::Result<()>
{
    let Some(f) = Fixture::single_worker(1).await? else {
        return Ok(());
    };
    let turn = f.turns[0];
    sqlx::query(
        "DELETE FROM responses.responses p USING memory.operator_turns t
          WHERE t.id = $1 AND p.request_id = t.start_request_id",
    )
    .bind(turn)
    .execute(f.persist.pool())
    .await?;
    sqlx::query("UPDATE memory.operator_turns SET judge_queued_at = now() WHERE id = $1")
        .bind(turn)
        .execute(f.persist.pool())
        .await?;
    let shared = LiveJudgeShared::default();

    let skipped = process_input(&f.judge(&f.persist, &shared), turn).await?;

    assert!(matches!(skipped, Completion::Skip), "{skipped:?}");
    assert_eq!(
        failure_of(&f, turn).await?.as_deref(),
        Some(NOTHING_TO_JUDGE)
    );
    assert!(!is_queued(&f, turn).await?, "the turn is not asked again");
    f.cleanup().await
}
