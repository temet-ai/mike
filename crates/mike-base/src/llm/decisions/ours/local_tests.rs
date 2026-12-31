use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::local::LocalModel;
use super::routes::Lane;
use crate::llm::LlmError;
use crate::llm::decisions::outcome_sync_support_tests::Env;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::{DecisionMode, DecisionSubject};
use crate::llm::decisions::{Answer, DecisionRequest, NoulCriteria, Question};
use crate::settings::SettingsOverlay;

fn reply(tokens: &[(&str, f64)]) -> ResponseTemplate {
    let likely: Vec<Value> = tokens
        .iter()
        .map(|(token, share)| json!({"token": token, "logprob": share.ln()}))
        .collect();
    ResponseTemplate::new(200).set_body_json(json!({
        "model": "small-1",
        "choices": [{"logprobs": {"content": [{"top_logprobs": likely}]}}],
        "usage": {"prompt_tokens": 40},
    }))
}

fn asked() -> DecisionRequest {
    DecisionRequest {
        model: "local/small-1".to_owned(),
        state: json!({"message": "do it"}),
        questions: BTreeMap::from([
            (
                "done".to_owned(),
                Question::Noul {
                    instructions: "Is it done?".to_owned(),
                    criteria: NoulCriteria {
                        yes: "It is.".to_owned(),
                        no: "It is not.".to_owned(),
                    },
                },
            ),
            (
                "which".to_owned(),
                Question::Choice {
                    instructions: "Which one?".to_owned(),
                    criteria: BTreeMap::from([
                        ("new".to_owned(), "a new one".to_owned()),
                        ("other".to_owned(), "another".to_owned()),
                    ]),
                },
            ),
        ]),
    }
}

const MEASURED: &str = "qwen3-4b-decisions-2";

fn named(name: &str, url: String) -> LocalModel {
    LocalModel::of(&SettingsOverlay {
        decisions_local_url: url,
        decisions_local_model: name.to_owned(),
        ..SettingsOverlay::default()
    })
}

fn model(url: String) -> LocalModel {
    named("small-1", url)
}

async fn serve(server: &MockServer, question: &str, slot: u8, reply: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(body_string_contains(question))
        .and(body_partial_json(
            json!({"id_slot": slot, "model": "small-1"}),
        ))
        .respond_with(reply)
        .mount(server)
        .await;
}

const SOON_ENOUGH: Duration = Duration::from_secs(30);

#[tokio::test]
async fn every_question_is_answered_from_the_likely_tokens_and_recorded_with_who_answered() {
    let server = MockServer::start().await;
    serve(
        &server,
        "Is it done?",
        0,
        reply(&[("yes", 0.6), (" No", 0.2)]),
    )
    .await;
    serve(
        &server,
        "Which one?",
        0,
        reply(&[("B", 0.7), ("A", 0.1), ("b", 0.2)]),
    )
    .await;

    let (_, call, result) = model(server.uri())
        .answer(
            "a_point_without_corrections",
            &asked(),
            Lane::Waited,
            SOON_ENOUGH,
        )
        .await;

    let answers = result.map(|response| response.answers).unwrap_or_default();
    let done = answers.get("done").and_then(Answer::noul).unwrap_or(0.0);
    assert!((done - 0.75).abs() < 1e-9, "{done}");
    assert!(
        matches!(answers.get("which"), Some(Answer::Choice { choice, probabilities, .. })
            if choice == "other" && (probabilities["other"] - 0.875).abs() < 1e-9),
        "{answers:?}"
    );
    assert_eq!(call.outcome, "ok");
    assert_eq!(call.served_model.as_deref(), Some("local/small-1"));
    assert_eq!(call.provider.as_deref(), Some("local"));
    let usage = call.usage.unwrap_or_default();
    assert_eq!(usage["input_tokens"], json!(80));
    assert_eq!(usage["output_tokens"], json!(2));
    assert_eq!(usage["parts_ms"]["requests"], json!(3));
}

async fn questions_sent(server: &MockServer) -> Vec<wiremock::Request> {
    let mut sent = server.received_requests().await.unwrap_or_default();
    sent.retain(|request| request.method == "POST");
    sent
}

async fn serve_sheets(server: &MockServer, reply: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path("/v1/systemone"))
        .respond_with(reply)
        .mount(server)
        .await;
}

#[tokio::test]
async fn a_decision_model_gets_all_questions_in_one_request() {
    let server = MockServer::start().await;
    let answers = json!({
        "model": "small-1",
        "answers": {
            "done": {"noul": 0.75},
            "which": {"probabilities": {"new": 0.1, "other": 0.9}},
        },
        "usage": {"input_tokens": 60},
    });
    serve_sheets(&server, ResponseTemplate::new(200).set_body_json(answers)).await;
    let (_, call, result) = model(server.uri())
        .answer("p", &asked(), Lane::Background, SOON_ENOUGH)
        .await;
    assert_eq!(result.ok().and_then(|r| r.noul("done")), Some(0.75));
    let usage = call.usage.unwrap_or_default();
    assert_eq!(usage["input_tokens"], json!(60));
    assert_eq!(usage["parts_ms"]["requests"], json!(1));
}

#[tokio::test]
async fn a_server_that_answers_as_another_model_is_not_believed() {
    let server = MockServer::start().await;
    let answers = json!({"model": "other-2", "answers": {"done": {"noul": 0.75}}});
    serve_sheets(&server, ResponseTemplate::new(200).set_body_json(answers)).await;
    let (_, call, result) = model(server.uri())
        .answer("p", &asked(), Lane::Waited, SOON_ENOUGH)
        .await;
    assert!(matches!(&result, Err(LlmError::Transport(why)) if why.contains("other-2")));
    assert_eq!(call.outcome, "transport_error");
}

#[tokio::test]
async fn a_failed_question_fails_the_call_and_says_whether_the_item_or_the_server_is_at_fault() {
    let server = MockServer::start().await;
    serve(&server, "Is it done?", 1, reply(&[("yes", 0.9)])).await;
    serve(
        &server,
        "Which one?",
        1,
        ResponseTemplate::new(400).set_body_string("exceeds the available context size"),
    )
    .await;
    let model = model(server.uri());
    let (_, call, result) = model
        .answer("p", &asked(), Lane::Background, SOON_ENOUGH)
        .await;
    assert!(matches!(result, Err(LlmError::Schema(_))), "{result:?}");
    assert_eq!(call.outcome, "schema_error");
    assert!(call.error.is_some_and(|e| e.contains("context size")));

    server.reset().await;
    let down = ResponseTemplate::new(503);
    serve(&server, "Is it done?", 1, down).await;
    let (_, call, result) = model
        .answer("p", &asked(), Lane::Background, SOON_ENOUGH)
        .await;
    assert!(
        matches!(result, Err(LlmError::Http { status: 503 })),
        "{result:?}"
    );
    assert_eq!(call.outcome, "http_error");
}

#[tokio::test]
async fn a_slow_answer_is_given_up_and_another_machine_is_not_asked_without_leave() {
    let server = MockServer::start().await;
    let slow = reply(&[("yes", 0.9)]).set_delay(Duration::from_secs(60));
    serve(&server, "Is it done?", 0, slow).await;
    let (_, call, result) = model(server.uri())
        .answer("p", &asked(), Lane::Waited, Duration::from_millis(20))
        .await;
    assert!(matches!(result, Err(LlmError::Timeout)), "{result:?}");
    assert_eq!(call.outcome, "timeout");

    let (_, _, result) = model("http://omit.example:11437".to_owned())
        .answer("p", &asked(), Lane::Waited, SOON_ENOUGH)
        .await;
    assert!(
        matches!(&result, Err(LlmError::Transport(why)) if why.contains("allow_remote_embedding")),
        "{result:?}"
    );
}

#[tokio::test]
async fn a_point_is_answered_without_a_key_and_the_record_says_who_answered() -> anyhow::Result<()>
{
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let server = MockServer::start().await;
    serve(
        &server,
        "Is it done?",
        0,
        reply(&[("yes", 0.9), ("no", 0.1)]),
    )
    .await;
    serve(&server, "Which one?", 0, reply(&[("A", 1.0)])).await;
    let overlay = SettingsOverlay {
        decisions_local_url: server.uri(),
        decisions_local_model: "small-1".to_owned(),
        ..SettingsOverlay::default()
    };
    let ours = Decider::with_mode(&env.handle, &overlay, "project_merge", DecisionMode::On);
    let request = asked();
    let answered = ours
        .ask(
            "test_v1",
            request.state,
            request.questions,
            DecisionSubject::default(),
            json!({}),
        )
        .await;

    assert_eq!(answered.error, None);
    assert_eq!(
        answered.choice("which").map(|(choice, _)| choice),
        Some("new")
    );
    let stored: (String, String, String, String) = sqlx::query_as(
        "SELECT model_requested, served_model, provider, outcome FROM decisions.records WHERE id = $1",
    )
    .bind(answered.record_id)
    .fetch_one(env.handle.pool())
    .await?;
    assert_eq!(
        stored,
        (
            "local/small-1".to_owned(),
            "local/small-1".to_owned(),
            "local".to_owned(),
            "ok".to_owned()
        )
    );
    env.finish().await
}

fn one(question: Question, state: Value) -> DecisionRequest {
    DecisionRequest {
        model: "local/small-1".to_owned(),
        state,
        questions: BTreeMap::from([("q".to_owned(), question)]),
    }
}

#[tokio::test]
async fn facts_too_long_for_the_model_are_shortened_until_they_fit() {
    let server = MockServer::start().await;
    let at_most = |bytes: usize, short: ResponseTemplate| {
        move |request: &wiremock::Request| {
            if request.body.len() > bytes {
                ResponseTemplate::new(400).set_body_string("input is too large to process")
            } else {
                short.clone()
            }
        }
    };
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(at_most(8_500, reply(&[("yes", 0.9), ("no", 0.1)])))
        .mount(&server)
        .await;
    let question = Question::Noul {
        instructions: "Is it done?".to_owned(),
        criteria: NoulCriteria {
            yes: "It is.".to_owned(),
            no: "It is not.".to_owned(),
        },
    };
    let long = one(
        question,
        json!({"ask": "do it", "log": "a line of a log ".repeat(5_000)}),
    );
    let (_, call, result) = model(server.uri())
        .answer("p", &long, Lane::Waited, SOON_ENOUGH)
        .await;
    assert_eq!(call.outcome, "ok", "{:?}", call.error);
    let noul = result.ok().and_then(|r| r.noul("q")).unwrap_or(0.0);
    assert!((noul - 0.9).abs() < 1e-9);
    let sent = questions_sent(&server).await;
    assert_eq!(
        sent.len(),
        3,
        "one sheet, which this server has not, and two chats"
    );
    assert!(String::from_utf8_lossy(&sent[2].body).contains("do it"));

    server.reset().await;
    let answers = json!({"model": "small-1", "answers": {"q": {"noul": 0.7}}});
    Mock::given(path("/v1/systemone"))
        .respond_with(at_most(
            6_000,
            ResponseTemplate::new(200).set_body_json(answers),
        ))
        .mount(&server)
        .await;
    let (_, _, result) = model(server.uri())
        .answer("p", &long, Lane::Waited, SOON_ENOUGH)
        .await;
    assert_eq!(result.ok().and_then(|r| r.noul("q")), Some(0.7));
    let sent = questions_sent(&server).await;
    assert_eq!(sent.len(), 2);
}

#[tokio::test]
async fn more_options_than_letters_are_asked_in_rounds_and_a_score_is_the_expected_level() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(reply(&[("B", 0.8), ("A", 0.2)]))
        .mount(&server)
        .await;
    let model = model(server.uri());
    let many = Question::Choice {
        instructions: "Which topic?".to_owned(),
        criteria: (0..80)
            .map(|n| (format!("topic-{n:02}"), "a topic".to_owned()))
            .chain([("none".to_owned(), "no topic fits".to_owned())])
            .collect(),
    };
    let (_, call, result) = model
        .answer("p", &one(many, json!({})), Lane::Waited, SOON_ENOUGH)
        .await;
    assert_eq!(call.outcome, "ok", "{:?}", call.error);
    assert!(matches!(
        result.as_ref().ok().and_then(|r| r.answers.get("q")),
        Some(Answer::Choice { choice, probabilities, .. })
            if choice == "topic-00" && probabilities.contains_key("none")
                && probabilities.len() == 3
    ));

    let score = Question::Score {
        instructions: "How much?".to_owned(),
        criteria: vec!["none".to_owned(), "half".to_owned(), "all".to_owned()],
    };
    let (_, _, result) = model
        .answer("p", &one(score, json!({})), Lane::Waited, SOON_ENOUGH)
        .await;
    assert!(matches!(
        result.as_ref().ok().and_then(|r| r.answers.get("q")),
        Some(Answer::Score { score, probabilities, .. })
            if (score - 0.8).abs() < 1e-9 && probabilities.len() == 3
    ));
}

#[tokio::test]
async fn questions_about_a_prompts_lessons_go_out_in_one_request() {
    let server = MockServer::start().await;
    let token = |text: &str, yes: f64| {
        json!({"token": text, "top_logprobs": [
            {"token": " yes", "logprob": yes.ln()},
            {"token": " no", "logprob": (1.0 - yes).ln()},
        ]})
    };
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(body_string_contains("grammar"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "model": MEASURED,
            "choices": [{"logprobs": {"content": [
                {"token": "A", "top_logprobs": []},
                token(" yes", 0.95),
                {"token": " B", "top_logprobs": []},
                token(" no", 0.01),
            ]}}],
            "usage": {"prompt_tokens": 500},
        })))
        .expect(1)
        .mount(&server)
        .await;
    let question = |id: &str| Question::Noul {
        instructions: format!("Does the lesson at `lessons.{id}` fit?"),
        criteria: NoulCriteria {
            yes: "It does.".to_owned(),
            no: "It does not.".to_owned(),
        },
    };
    let request = DecisionRequest {
        model: "local/small-1".to_owned(),
        state: json!({"task": "fix it", "lessons": {"7": {"text": "one"}, "8": {"text": "two"}}}),
        questions: BTreeMap::from([
            ("lesson_7".to_owned(), question("7")),
            ("lesson_8".to_owned(), question("8")),
        ]),
    };
    let (_, call, result) = named(MEASURED, server.uri())
        .answer("lesson_supply", &request, Lane::Waited, SOON_ENOUGH)
        .await;
    let answers = result.map(|response| response.answers).unwrap_or_default();
    let yes = |key: &str| answers.get(key).and_then(Answer::noul).unwrap_or(0.5);
    assert!(
        yes("lesson_7") > 0.5 && yes("lesson_8") < 0.5,
        "{answers:?}"
    );
    let usage = call.usage.unwrap_or_default();
    assert_eq!(usage["input_tokens"], json!(500));
    assert_eq!(usage["parts_ms"]["requests"], json!(2));
}

#[tokio::test]
async fn joined_requests_use_one_post_and_keep_both_request_ids() {
    let server = MockServer::start().await;
    let first = uuid::Uuid::new_v4();
    let second = uuid::Uuid::new_v4();
    Mock::given(method("POST"))
        .and(path("/v1/systemone"))
        .and(wiremock::matchers::header(
            "x-request-id",
            first.to_string(),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "model":"small-1","answers":{
                "done":{"noul":0.75},"which":{"probabilities":{"new":0.1,"other":0.9}}
            },"usage":{"input_tokens":60}
        })))
        .expect(1)
        .mount(&server)
        .await;
    let local = model(server.uri());
    let request = asked();
    let deadline = tokio::time::Instant::now() + SOON_ENOUGH;
    let call = |id| {
        super::local::in_prompt(
            id,
            deadline,
            local.answer("p", &request, Lane::Waited, SOON_ENOUGH),
        )
    };
    let ((_, one, a), (_, two, b)) = tokio::join!(biased; call(first), call(second));
    assert_eq!(a.ok().and_then(|r| r.noul("done")), Some(0.75));
    assert_eq!(b.ok().and_then(|r| r.noul("done")), Some(0.75));
    assert_eq!(one.usage.unwrap_or_default()["parts_ms"]["requests"], 1);
    let usage = two.usage.unwrap_or_default();
    assert_eq!(usage["parts_ms"]["request_id"], json!(second));
    assert_eq!(usage["parts_ms"]["joined_request_id"], json!(first));
    assert_eq!(usage["parts_ms"]["requests"], 0);
}

#[tokio::test(start_paused = true)]
async fn prompt_out_of_budget_starts_no_model_call() {
    let id = uuid::Uuid::new_v4();
    let deadline = tokio::time::Instant::now() + Duration::from_millis(20);
    let local = model("http://127.0.0.1:1".to_owned());
    let (_, call, result) = super::local::in_prompt(
        id,
        deadline,
        local.answer("lesson_supply", &asked(), Lane::Waited, SOON_ENOUGH),
    )
    .await;
    assert!(matches!(result, Err(LlmError::Timeout)));
    assert_eq!(call.usage.unwrap_or_default()["parts_ms"]["requests"], 0);
    assert!(super::local::prompt_trace().is_none());
}
