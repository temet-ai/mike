use std::collections::BTreeMap;

use serde_json::{Value, json};
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use crate::api::cross_crate_tests::api_project_knowledge_rerank_tests::seed_project_with_documents;
use crate::api::rerank_search::harness::Harness;
use crate::llm::decisions::{trace, typed_stub};
use crate::search_events::used_order::WAITS_AT_MOST;

const DECIDED: &str = "SELECT jsonb_build_object(
        'outcome', t.outcome, 'deadline_ms', t.deadline_ms, 'action', e.action,
        'effective', e.effective, 'applied', r.applied, 'fail_open', r.fail_open, 'recorded', r.outcome)
   FROM memory.search_events s
   JOIN decisions.opportunities o ON o.subject_key = 'search:' || s.decided_as
   JOIN decisions.attempts t ON t.opportunity_id = o.id
   JOIN decisions.effects e ON e.attempt_id = t.id
   JOIN decisions.records r ON r.id = t.record_id
  ORDER BY s.id";

fn the_last_first(request: &Request) -> ResponseTemplate {
    let asked: Value = request.body_json().unwrap_or_default();
    let options = asked["questions"]["used_result"]["criteria"].as_object();
    let shares: BTreeMap<&String, f64> = options
        .into_iter()
        .flat_map(|options| options.keys().zip([0.1, 0.2, 0.7]))
        .collect();
    let answer = json!({ "type": "choice", "choice": "result_3", "probabilities": shares });
    let reply = json!({ "model": "small-1", "answers": { "used_result": answer } });
    ResponseTemplate::new(200).set_body_json(reply)
}

struct World {
    harness: Harness,
    model: MockServer,
    route: String,
}

impl World {
    async fn boot() -> anyhow::Result<Self> {
        let harness = Harness::boot().await?;
        let project = seed_project_with_documents(&harness).await?;
        Ok(Self {
            harness,
            model: MockServer::start().await,
            route: format!("/api/knowledge/search?project={project}&query=cache"),
        })
    }

    fn turn_the_decisions_on(&self) {
        let in_force = &self.harness.state.in_force;
        in_force.update_settings(|settings| typed_stub::answer_from(settings, &self.model.uri()));
        let mut toggles = (*in_force.toggles()).clone();
        toggles.decisions = true;
        in_force.set_toggles(toggles);
    }

    async fn references(&self) -> anyhow::Result<Vec<String>> {
        let (status, answer) = self.harness.get(&self.route).await?;
        anyhow::ensure!(status.is_success(), "{answer}");
        let items = answer["items"].as_array().into_iter().flatten();
        Ok(items
            .filter_map(|item| item["reference"].as_str().map(str::to_owned))
            .collect())
    }

    async fn decided(&self) -> anyhow::Result<Vec<Value>> {
        self.harness.settled().await;
        trace::settled(&self.harness.handle).await;
        Ok(sqlx::query_scalar(DECIDED)
            .fetch_all(self.harness.handle.pool())
            .await?)
    }
}

#[tokio::test]
async fn knowledge_search_shows_first_what_the_model_expects_to_be_used() -> anyhow::Result<()> {
    let world = World::boot().await?;
    let found = world.references().await?;
    assert_eq!(found.len(), 3);
    Mock::given(method("POST"))
        .respond_with(the_last_first)
        .mount(&world.model)
        .await;
    world.turn_the_decisions_on();

    let mut turned = found;
    turned.reverse();
    assert_eq!(world.references().await?, turned);

    let decided = world.decided().await?;
    assert_eq!(decided.len(), 1);
    let limit = u128::from(decided[0]["deadline_ms"].as_u64().unwrap_or_default());
    assert!(limit > 0 && limit <= WAITS_AT_MOST.as_millis(), "{limit}");
    for (field, value) in [
        ("outcome", json!("answered")),
        ("action", json!("ordered")),
        ("effective", json!("result_3")),
        ("applied", json!("ordered")),
        ("fail_open", json!(false)),
    ] {
        assert_eq!(decided[0][field], value, "{field}");
    }
    world.harness.cleanup().await
}

#[tokio::test]
async fn knowledge_search_keeps_its_order_when_the_model_fails_and_the_record_says_so()
-> anyhow::Result<()> {
    let world = World::boot().await?;
    let found = world.references().await?;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&world.model)
        .await;
    world.turn_the_decisions_on();

    assert_eq!(world.references().await?, found);

    let decided = world.decided().await?;
    assert_eq!(decided.len(), 1);
    for (field, value) in [
        ("outcome", json!("http_error")),
        ("recorded", json!("http_error")),
        ("action", json!("none")),
        ("effective", json!("result_1")),
        ("applied", json!("none")),
        ("fail_open", json!(true)),
    ] {
        assert_eq!(decided[0][field], value, "{field}");
    }
    world.harness.cleanup().await
}
