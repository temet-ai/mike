use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use crate::api::cross_crate_tests::rerank_nightly_first_ten_tests::{
    session_with_turn, unused_search,
};
use crate::api::cross_crate_tests::rerank_nightly_worker_tests::{
    AlwaysIdle, at, seeded_documents,
};
use crate::api::rerank_search::harness::Harness;
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::typed_stub;
use crate::rerank_nightly::first_ten::{ResultGrade, Scored};
use crate::rerank_nightly::search_decide::{self, NoAnswer, SearchJev};
use crate::rerank_nightly::{Pass, night_pass, quiet_budget};

const STUCK: &str = "cache stuck";

#[derive(Clone, Copy, Default)]
enum Model {
    #[default]
    Down,
    Answers,
    FailsStuck,
    RefusesStuck,
}

struct Night {
    harness: Harness,
    model: Arc<Mutex<Model>>,
    server: MockServer,
    references: Vec<String>,
    searches: [i64; 2],
}

fn answer(model: Model, request: &Request) -> ResponseTemplate {
    let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
    let stuck = body["state"]["query"] == STUCK;
    let first = match (model, stuck) {
        (Model::Down, _) | (Model::FailsStuck, true) => return ResponseTemplate::new(500),
        (Model::RefusesStuck, true) => json!({"type": "refusal"}),
        _ => json!({"type": "noul", "noul": 0.9}),
    };
    ResponseTemplate::new(200).set_body_json(json!({
        "model": "small-1",
        "answers": {"result_1": first, "result_2": {"type": "noul", "noul": 0.1}},
        "usage": {}
    }))
}

impl Night {
    async fn with_two_searches() -> anyhow::Result<Self> {
        let harness = Harness::boot().await?;
        harness.enable_rerank(2_000);
        harness.reranker_prefers_later_documents(None).await;
        let rescue = json!(0.025);
        harness
            .state
            .rerank_service()
            .apply_setting("rerank.rescue_score", &rescue);
        let model = Arc::new(Mutex::new(Model::default()));
        let server = MockServer::start().await;
        let answers = Arc::clone(&model);
        Mock::given(method("POST"))
            .and(path(typed_stub::PATH))
            .respond_with(move |request: &Request| {
                let model = answers.lock().map(|m| *m).unwrap_or_default();
                answer(model, request)
            })
            .mount(&server)
            .await;
        harness
            .state
            .in_force
            .update_settings(|settings| typed_stub::answer_from(settings, &server.uri()));
        let mut toggles = (*harness.state.in_force.toggles()).clone();
        toggles.decisions = true;
        harness.state.in_force.set_toggles(toggles);
        let (project, references) = seeded_documents(&harness).await?;
        anyhow::ensure!(references.len() == 3, "three documents must match");
        let session = session_with_turn(&harness, project).await?;
        let returned = json!([
            {"reference": references[0], "shown": "a document"},
            {"reference": references[2], "shown": "a document"}
        ]);
        let stuck = unused_search(&harness, Some(session), &returned).await?;
        let other = unused_search(&harness, Some(session), &returned).await?;
        sqlx::query("UPDATE memory.search_events SET query = $2 WHERE id = $1")
            .bind(stuck)
            .bind(STUCK)
            .execute(harness.handle.pool())
            .await?;
        Ok(Self {
            harness,
            model,
            server,
            references,
            searches: [stuck, other],
        })
    }

    async fn pass_when(&self, model: Model) -> Pass {
        if let Ok(mut current) = self.model.lock() {
            *current = model;
        }
        let state = self.harness.state.knowledge_state();
        let budget = quiet_budget(&state);
        night_pass(&state, &self.harness.handle, &budget, at(23), &AlwaysIdle).await
    }

    async fn grades(&self) -> anyhow::Result<Vec<(i64, Vec<String>)>> {
        Ok(sqlx::query_as(
            "SELECT event_id, relevant_references FROM memory.search_grades ORDER BY event_id",
        )
        .fetch_all(self.harness.handle.pool())
        .await?)
    }

    fn answered(&self, search: i64) -> (i64, Vec<String>) {
        (search, vec![self.references[0].clone()])
    }

    async fn calls(&self) -> usize {
        let received = self.server.received_requests().await;
        received.unwrap_or_default().len()
    }
}

#[tokio::test]
async fn night_pass_with_a_model_that_is_down_grades_nothing_and_the_next_pass_stores_its_answers()
-> anyhow::Result<()> {
    let night = Night::with_two_searches().await?;

    let down = night.pass_when(Model::Down).await;

    assert_eq!((down.graded, down.unanswered, down.stopped), (0, 1, None));
    assert!(down.tuned.is_some(), "the phases without a model go on");
    assert_eq!(night.calls().await, 1, "grading ends at the first failure");
    assert_eq!(night.grades().await?, []);

    let up = night.pass_when(Model::Answers).await;

    let [stuck, other] = night.searches;
    assert_eq!((up.graded, up.unanswered), (2, 0));
    assert_eq!(
        night.grades().await?,
        [night.answered(stuck), night.answered(other)]
    );
    night.harness.cleanup().await
}

#[tokio::test]
async fn night_pass_with_a_search_that_always_fails_grades_the_one_behind_it() -> anyhow::Result<()>
{
    let night = Night::with_two_searches().await?;

    let first = night.pass_when(Model::FailsStuck).await;
    let second = night.pass_when(Model::FailsStuck).await;

    assert_eq!((first.graded, first.unanswered), (0, 1));
    assert_eq!((second.graded, second.unanswered), (1, 1));
    assert_eq!(night.grades().await?, [night.answered(night.searches[1])]);
    night.harness.cleanup().await
}

#[tokio::test]
async fn night_pass_with_one_refused_search_goes_on_and_past_the_budget_it_stays_ungraded()
-> anyhow::Result<()> {
    let night = Night::with_two_searches().await?;
    let [stuck, other] = night.searches;

    let pass = night.pass_when(Model::RefusesStuck).await;

    assert_eq!((pass.graded, pass.unanswered), (1, 1));
    assert_eq!(night.grades().await?, [night.answered(other)]);
    let env = night.harness.state.decision_env();
    let jev = SearchJev::open(env.as_ref(), 0)
        .await
        .ok_or_else(|| anyhow::anyhow!("the point is off"))?;
    let mut results = [ResultGrade {
        reference: night.references[0].clone(),
        position: 1,
        query_score: Some(0.01),
        turn_score: None,
        relevant: Some(false),
    }];
    let search = |event_id| Scored {
        candidates: &[],
        texts: &[],
        jev: None,
        query: "cache",
        turn_prompt: None,
        used: &[],
        event_id,
        subject: DecisionSubject::default(),
    };
    let texts = [Some("a document")];

    let never_asked = search_decide::grade(&jev, &search(other), &mut results, &texts).await;
    let asked_before = search_decide::grade(&jev, &search(stuck), &mut results, &texts).await;

    assert_eq!(never_asked, Ok(()));
    assert_eq!(asked_before, Err(NoAnswer::ThisSearch));
    assert_eq!(results[0].relevant, Some(false));
    night.harness.cleanup().await
}
