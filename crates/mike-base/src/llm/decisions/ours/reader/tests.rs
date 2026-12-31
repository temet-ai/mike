use std::time::Duration;

use serde_json::{Value, json};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::shape::Shaper;
use crate::llm::decisions::ours::local::LocalModel;
use crate::llm::decisions::ours::routes::Lane;
use crate::llm::decisions::{Answer, DecisionRequest, NoulCriteria, Question};
use crate::settings::SettingsOverlay;

#[test]
fn a_page_never_holds_more_than_it_may_however_large_its_parts_are() {
    let tokenizer = tokenizer().to_string();
    let shaper = Shaper::new(tokenizer.as_bytes(), 512, (8, 9)).unwrap_or_else(|e| panic!("{e}"));
    let facts = json!({"log": "word ".repeat(9_000)});
    for parts in [
        vec![768],
        vec![769],
        vec![960],
        vec![1_020],
        vec![300, 300, 300],
        vec![10],
    ] {
        let shared = shaper.shared(&facts, 1_024, &parts).len();
        let largest = parts.iter().max().copied().unwrap_or(0);
        assert!(shared + largest <= 1_024, "{parts:?} beside {shared}");
    }
}

fn yes_or_no() -> Question {
    Question::Noul {
        instructions: "Is it?".to_owned(),
        criteria: NoulCriteria {
            yes: "It is.".to_owned(),
            no: "It is not.".to_owned(),
        },
    }
}

fn request(keys: &[&str]) -> DecisionRequest {
    let which = Question::Choice {
        instructions: "Which?".to_owned(),
        criteria: [("a", "A"), ("none", "nothing")]
            .map(|(key, means)| (key.to_owned(), means.to_owned()))
            .into(),
    };
    let level = Question::Score {
        instructions: "How much?".to_owned(),
        criteria: vec!["little".to_owned(), "much".to_owned()],
    };
    let question = |key: &str| match key {
        "which" => which.clone(),
        "level" => level.clone(),
        _ => yes_or_no(),
    };
    DecisionRequest {
        model: "local/large".to_owned(),
        state: json!({"threads": [{"slug": "a"}]}),
        questions: keys
            .iter()
            .map(|key| ((*key).to_owned(), question(key)))
            .collect(),
    }
}

fn tokenizer() -> Value {
    json!({
        "version": "1.0", "truncation": null, "padding": null, "normalizer": null,
        "pre_tokenizer": {"type": "Whitespace"}, "post_processor": null, "decoder": null,
        "added_tokens": [{"id": 1, "content": "[unused1]", "single_word": false, "lstrip": false, "rstrip": false, "normalized": false, "special": true}],
        "model": {"type": "WordLevel", "vocab": {"[UNK]": 0, "[unused1]": 1, "slug": 2}, "unk_token": "[UNK]"},
    })
}

fn body(scores: &[&[f32]]) -> Vec<u8> {
    let mut out = Vec::new();
    for some in scores {
        out.extend(u32::try_from(some.len()).unwrap_or(0).to_le_bytes());
        some.iter()
            .for_each(|score| out.extend(score.to_le_bytes()));
    }
    out
}

async fn knows(server: &MockServer, name: &str) {
    let about = json!({
        "name": name, "questions": ["p/sure", "p/which", "any", "p/item_*"],
        "answers": {"p/sure": ["no", "yes"], "p/which": [], "any": [], "p/item_*": ["no", "yes"]},
        "dynamic": ["p/which", "any"], "worded": [], "tokens": 96, "start": 8, "end": 9,
    });
    for (at, reply) in [("/reader", about), ("/tokenizer", tokenizer())] {
        Mock::given(method("GET"))
            .and(path(at))
            .respond_with(ResponseTemplate::new(200).set_body_json(reply))
            .up_to_n_times(1)
            .mount(server)
            .await;
    }
}

async fn reads(server: &MockServer, name: &str, reply: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path("/read"))
        .and(header("x-reader", name))
        .respond_with(reply)
        .mount(server)
        .await;
}

fn model(url: String) -> LocalModel {
    LocalModel::of(&SettingsOverlay {
        decisions_local_url: url,
        decisions_local_model: "large".to_owned(),
        ..SettingsOverlay::default()
    })
}

#[tokio::test]
async fn the_reader_answers_learned_and_new_questions_in_one_request_and_is_named() {
    let server = MockServer::start().await;
    knows(&server, "reader-1").await;
    let scores = body(&[&[0.2, 0.8], &[0.1, 0.9], &[0.75, 0.25], &[0.4, 0.6]]);
    let reply = ResponseTemplate::new(200).set_body_bytes(scores);
    reads(&server, "reader-1", reply.insert_header("x-read-ms", "0.1")).await;
    let (_, call, result) = model(server.uri())
        .answer(
            "p",
            &request(&["level", "new", "sure", "which"]),
            Lane::Waited,
            Duration::from_secs(10),
        )
        .await;
    assert_eq!(call.served_model.as_deref(), Some("local/reader-1"));
    let answers = result.map(|reply| reply.answers).unwrap_or_default();
    let near = |got: Option<f64>, want: f64| got.is_some_and(|got| (got - want).abs() < 1e-6);
    assert!(
        matches!(&answers["level"], Answer::Score { score, .. } if near(Some(*score), 0.6)),
        "{answers:?}"
    );
    assert!(near(answers["new"].noul(), 0.75), "{answers:?}");
    assert!(near(answers["sure"].noul(), 0.8), "{answers:?}");
    assert!(matches!(&answers["which"], Answer::Choice { choice, .. } if choice == "a"));
    let parts = &call.usage.unwrap_or_default()["parts_ms"];
    assert_eq!(
        (&parts["requests"], &parts["read"]),
        (&json!(1), &json!(0.1))
    );
}

async fn reads_sent(server: &MockServer) -> Vec<Vec<u8>> {
    let requests = server.received_requests().await.unwrap_or_default();
    let reads = requests.into_iter().filter(|r| r.url.path() == "/read");
    reads.map(|request| request.body).collect()
}

#[tokio::test]
async fn a_server_that_rested_is_woken_once_and_its_reader_is_known_when_the_question_comes() {
    let server = MockServer::start().await;
    knows(&server, "reader-1").await;
    let reply = ResponseTemplate::new(200).set_body_bytes(body(&[&[0.2, 0.8]]));
    reads(&server, "reader-1", reply).await;
    super::wake(server.uri()).await;
    super::wake(server.uri()).await;
    assert_eq!(reads_sent(&server).await, [vec![0; 4]]);
    let (_, _, result) = model(server.uri())
        .answer(
            "p",
            &request(&["sure"]),
            Lane::Waited,
            Duration::from_secs(10),
        )
        .await;
    assert!(result.is_ok_and(|reply| reply.noul("sure").is_some()));
    super::wake(server.uri()).await;
    assert_eq!(reads_sent(&server).await.len(), 2);
}

#[tokio::test]
async fn a_server_without_a_reader_is_left_alone() {
    let server = MockServer::start().await;
    super::wake(server.uri()).await;
    assert!(reads_sent(&server).await.is_empty());
}

#[tokio::test]
async fn questions_are_recorded_under_the_name_of_the_reader_once_it_is_known() {
    let server = MockServer::start().await;
    knows(&server, "reader-1").await;
    let reply = ResponseTemplate::new(200).set_body_bytes(body(&[&[0.2, 0.8]]));
    reads(&server, "reader-1", reply).await;
    let before = model(server.uri());
    assert_eq!(before.name(), "local/large");
    let (_, call, _) = before
        .answer(
            "p",
            &request(&["sure"]),
            Lane::Waited,
            Duration::from_secs(10),
        )
        .await;
    assert_eq!(call.served_model.as_deref(), Some("local/reader-1"));
    assert_eq!(model(server.uri()).name(), "local/reader-1");
    assert_eq!(model(format!("{}/", server.uri())).name(), "local/reader-1");
}

#[tokio::test]
async fn a_reader_that_was_replaced_is_read_about_again_and_the_call_is_answered() {
    let server = MockServer::start().await;
    knows(&server, "reader-1").await;
    knows(&server, "reader-2").await;
    reads(&server, "reader-1", ResponseTemplate::new(409)).await;
    let reply = ResponseTemplate::new(200).set_body_bytes(body(&[&[0.2, 0.8]]));
    reads(&server, "reader-2", reply).await;
    let (_, call, result) = model(server.uri())
        .answer(
            "p",
            &request(&["sure"]),
            Lane::Waited,
            Duration::from_secs(10),
        )
        .await;
    assert_eq!(call.served_model.as_deref(), Some("local/reader-2"));
    assert!(result.is_ok_and(|reply| reply.noul("sure").is_some()));
}

fn about_items(task: &str, numbers: &[&str]) -> DecisionRequest {
    let question = |number: &&str| {
        let asked = Question::Noul {
            instructions: format!("Is `items.{number}` it?"),
            criteria: NoulCriteria {
                yes: "It is.".to_owned(),
                no: "It is not.".to_owned(),
            },
        };
        (format!("item_{number}"), asked)
    };
    DecisionRequest {
        state: json!({"task": task, "items": {"7": {"text": "slug"}, "12": {"text": "slug slug"}}}),
        questions: numbers.iter().map(question).collect(),
        ..request(&[])
    }
}

async fn reads_once(server: &MockServer, name: &str, status: u16, scores: &[&[f32]]) {
    Mock::given(method("POST"))
        .and(path("/read"))
        .and(header("x-reader", name))
        .respond_with(ResponseTemplate::new(status).set_body_bytes(body(scores)))
        .up_to_n_times(1)
        .mount(server)
        .await;
}

async fn yes_shares(model: &LocalModel, request: DecisionRequest) -> (Vec<Option<f64>>, Value) {
    let within = Duration::from_secs(10);
    let (_, call, reply) = model.answer("p", &request, Lane::Waited, within).await;
    let keys = request.questions.keys();
    let shares = keys.map(|key| reply.as_ref().ok()?.noul(key)).collect();
    let parts = &call.usage.unwrap_or_default()["parts_ms"];
    let counts = json!([parts["requests"], parts["remembered"]]);
    (shares, counts)
}

#[tokio::test]
async fn an_item_read_before_is_remembered_also_beside_others_while_the_shared_facts_stay() {
    let server = MockServer::start().await;
    knows(&server, "reader-1").await;
    for share in [0.75, 0.25, 0.5] {
        reads_once(&server, "reader-1", 200, &[&[1.0 - share, share]]).await;
    }
    let model = model(server.uri());
    let one = yes_shares(&model, about_items("slug", &["7"])).await;
    assert_eq!(one, (vec![Some(0.75)], json!([1, 0])));
    let both = vec![Some(0.25), Some(0.75)];
    let new_beside_known = yes_shares(&model, about_items("slug", &["7", "12"])).await;
    assert_eq!(new_beside_known, (both.clone(), json!([1, 1])));
    let all_known = yes_shares(&model, about_items("slug", &["7", "12"])).await;
    assert_eq!(all_known, (both, json!([0, 2])));
    let other_facts = yes_shares(&model, about_items("slug slug", &["7"])).await;
    assert_eq!(other_facts, (vec![Some(0.5)], json!([1, 0])));
}

#[tokio::test]
async fn another_reader_remembers_nothing_of_the_one_before() {
    let server = MockServer::start().await;
    knows(&server, "reader-1").await;
    knows(&server, "reader-2").await;
    reads_once(&server, "reader-1", 200, &[&[0.25, 0.75]]).await;
    reads_once(&server, "reader-1", 409, &[]).await;
    for share in [0.5, 0.25] {
        reads_once(&server, "reader-2", 200, &[&[1.0 - share, share]]).await;
    }
    let model = model(server.uri());
    let first = yes_shares(&model, about_items("slug", &["7"])).await;
    assert_eq!(first.0, [Some(0.75)]);
    let replaced = yes_shares(&model, about_items("slug slug", &["7"])).await;
    assert_eq!(replaced.0, [Some(0.5)]);
    let asked_again = yes_shares(&model, about_items("slug", &["7"])).await;
    assert_eq!(asked_again, (vec![Some(0.25)], json!([1, 0])));
}

#[tokio::test]
async fn shares_that_are_no_numbers_are_not_remembered() {
    let server = MockServer::start().await;
    knows(&server, "reader-1").await;
    reads_once(&server, "reader-1", 200, &[&[f32::NAN, f32::NAN]]).await;
    reads_once(&server, "reader-1", 200, &[&[0.25, 0.75]]).await;
    let model = model(server.uri());
    yes_shares(&model, about_items("slug", &["7"])).await;
    let again = yes_shares(&model, about_items("slug", &["7"])).await;
    assert_eq!(again, (vec![Some(0.75)], json!([1, 0])));
}

#[tokio::test]
async fn a_server_without_a_reader_is_asked_as_before() {
    let server = MockServer::start().await;
    let answers = json!({"model": "large", "answers": {"sure": {"noul": 0.5}}});
    Mock::given(method("POST"))
        .and(path("/v1/systemone"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answers))
        .mount(&server)
        .await;
    let (_, call, result) = model(server.uri())
        .answer(
            "p",
            &request(&["sure"]),
            Lane::Waited,
            Duration::from_secs(10),
        )
        .await;
    assert_eq!(call.served_model.as_deref(), Some("local/large"));
    assert_eq!(result.ok().and_then(|reply| reply.noul("sure")), Some(0.5));
}

#[tokio::test]
async fn a_reply_that_is_late_is_asked_for_again_and_the_first_one_counts() {
    let server = MockServer::start().await;
    knows(&server, "reader-1").await;
    let reply = |yes: f32| ResponseTemplate::new(200).set_body_bytes(body(&[&[1.0 - yes, yes]]));
    let lost = reply(0.1).set_delay(Duration::from_millis(700));
    Mock::given(method("POST"))
        .and(path("/read"))
        .respond_with(lost)
        .up_to_n_times(1)
        .mount(&server)
        .await;
    reads(&server, "reader-1", reply(0.8)).await;
    let (_, call, result) = model(server.uri())
        .answer(
            "p",
            &request(&["sure"]),
            Lane::Waited,
            Duration::from_secs(10),
        )
        .await;
    let yes = result.ok().and_then(|reply| reply.noul("sure"));
    assert!(yes.is_some_and(|yes| (yes - 0.8).abs() < 1e-6), "{yes:?}");
    assert!(call.latency_ms.is_some_and(|ms| ms < 700));
}

#[tokio::test]
async fn a_newer_reader_is_fetched_while_the_one_before_it_answers() {
    let server = MockServer::start().await;
    knows(&server, "reader-1").await;
    let reply = |yes: f32| {
        ResponseTemplate::new(200)
            .set_body_bytes(body(&[&[1.0 - yes, yes]]))
            .insert_header("x-newest", "reader-2")
    };
    reads(&server, "reader-1", reply(0.2)).await;
    reads(&server, "reader-2", reply(0.8)).await;
    let model = model(server.uri());
    let call = async || {
        let (_, call, _) = model
            .answer(
                "p",
                &request(&["sure"]),
                Lane::Waited,
                Duration::from_secs(10),
            )
            .await;
        call.served_model
    };
    assert_eq!(call().await.as_deref(), Some("local/reader-1"));
    knows(&server, "reader-2").await;
    let changed = async {
        while call().await.as_deref() != Some("local/reader-2") {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    assert!(
        tokio::time::timeout(Duration::from_secs(5), changed)
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn shares_that_do_not_fit_the_questions_fail_the_call_and_are_not_remembered() {
    let bad: [&[&[f32]]; 5] = [
        &[&[0.2, 0.3, 0.5]],
        &[&[0.2, 0.8], &[0.2, 0.8]],
        &[],
        &[&[f32::NAN, 0.8]],
        &[&[0.0, 0.0]],
    ];
    for (n, shares) in bad.into_iter().enumerate() {
        let server = MockServer::start().await;
        knows(&server, "reader-1").await;
        let model = model(server.uri());
        let ask = async || {
            let within = Duration::from_secs(10);
            let mut request = request(&["sure"]);
            request.state = json!({ "words": "word ".repeat(n + 1) });
            let (_, call, result) = model.answer("p", &request, Lane::Waited, within).await;
            (
                call.outcome,
                result.ok().and_then(|reply| reply.noul("sure")),
            )
        };
        let wrong = ResponseTemplate::new(200).set_body_bytes(body(shares));
        Mock::given(method("POST"))
            .and(path("/read"))
            .respond_with(wrong)
            .up_to_n_times(1)
            .mount(&server)
            .await;
        assert_eq!(ask().await, ("schema_error", None), "{shares:?}");
        let right = ResponseTemplate::new(200).set_body_bytes(body(&[&[0.25, 0.75]]));
        reads(&server, "reader-1", right).await;
        assert_eq!(ask().await, ("ok", Some(0.75)), "{shares:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn repeated_hints_do_not_hide_a_rest_or_shorten_a_real_calls_window() {
    let server = super::Server::with(String::new(), Ok(None));
    assert!(server.asked_after_a_rest(false));
    tokio::time::advance(super::RESTS_AFTER).await;
    assert!(!server.asked_after_a_rest(false));
    tokio::time::advance(std::time::Duration::from_millis(1)).await;
    assert!(server.asked_after_a_rest(false));
    tokio::time::advance(super::RESTS_AFTER).await;
    assert!(!server.asked_after_a_rest(true));
    tokio::time::advance(std::time::Duration::from_millis(1)).await;
    assert!(!server.asked_after_a_rest(false));
}

#[tokio::test]
async fn startup_loads_the_tokenizer_once_without_a_read() {
    let server = MockServer::start().await;
    knows(&server, "reader-1").await;
    let overlay = SettingsOverlay {
        decisions_local_url: format!("{}/", server.uri()),
        ..SettingsOverlay::default()
    };
    super::preload(&overlay).await;
    super::preload(&overlay).await;
    assert_eq!(super::name_at(&server.uri()).as_deref(), Some("reader-1"));
    let requests = server.received_requests().await.unwrap_or_default();
    let paths: Vec<_> = requests.iter().map(|r| r.url.path()).collect();
    assert_eq!(paths, ["/reader", "/tokenizer"]);
    let reply = ResponseTemplate::new(200).set_body_bytes(body(&[&[0.2, 0.8]]));
    reads(&server, "reader-1", reply).await;
    super::wake(server.uri()).await;
    let (_, call, result) = model(server.uri())
        .answer(
            "p",
            &request(&["sure"]),
            Lane::Waited,
            Duration::from_secs(10),
        )
        .await;
    assert!(result.is_ok());
    assert!(call.usage.unwrap_or_default()["parts_ms"]["after_wake"].is_number());
}
