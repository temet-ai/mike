use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::llm::decisions::learning::cutoffs::Cutoffs;
use crate::llm::decisions::learning::made_up_cases::alone_with_the_models_in_force;
use crate::llm::decisions::learning::model::{Input, Kind, Model};
use crate::llm::decisions::learning::served::{Served, put_in_force};
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::typed_stub;
use crate::store::persistence::test_support::acquire_ephemeral_db;

const BY_THE_MODEL: f64 = 0.9;

fn accepts_what_was_asked_for_often() -> Served {
    let model = Model {
        kind: Kind::Fixed,
        inputs: vec![Input {
            name: "asked_times".to_owned(),
            always: true,
            low: 0.0,
            high: 10.0,
            spread: 1.0,
        }],
        answers: vec!["accept".to_owned(), "reject".to_owned()],
        weights: vec![vec![1.0], vec![0.0]],
        base: vec![-5.0, 0.0],
        temperature: 1.0,
        decides_from: 0.6,
        cutoffs: Cutoffs::none_needed(),
    };
    Served {
        point: POINT.to_owned(),
        variant: QUESTION_SET.to_owned(),
        axis: "proposal_*".to_owned(),
        artifact_id: 1,
        digest: model.digest(),
        model,
        cutoffs_now: None,
        whole_call: true,
    }
}

fn candidate(id: i64, asked_times: Option<u32>) -> Candidate {
    let mut item = json!({ "id": id });
    if let Some(times) = asked_times {
        item["asked_times"] = json!(times);
    }
    Candidate {
        key: format!("fitted_queue:{id}"),
        question_key: format!("proposal_{id}"),
        label: "proposal",
        item,
    }
}

async fn model_that_accepts(list: &[Candidate]) -> MockServer {
    let picked = json!({
        "type": "choice", "choice": "accept",
        "probabilities": {"accept": BY_THE_MODEL, "reject": 0.05, "duplicate": 0.05}
    });
    let answers: Map<String, Value> = list
        .iter()
        .map(|one| (one.question_key.clone(), picked.clone()))
        .collect();
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"model": "small-1", "answers": answers})),
        )
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn a_list_is_ordered_by_one_answerer_whatever_was_kept_before() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let _alone = alone_with_the_models_in_force().await;
    let sure: Vec<Candidate> = (0..6)
        .map(|n| candidate(910_000 + n, Some(if n % 2 == 0 { 9 } else { 1 })))
        .collect();
    let mut with_a_miss = sure.clone();
    with_a_miss.push(candidate(910_006, None));
    let server = model_that_accepts(&with_a_miss).await;
    let overlay = typed_stub::overlay(&server.uri());
    let decider = Decider::with_mode(&persist, &overlay, POINT, DecisionMode::On);
    let filled = async |list: &[Candidate]| {
        let one = one_answerer(&decider, list);
        fill(&one, list).await;
        in_force(&one, list).accept
    };
    let calls = async || server.received_requests().await.unwrap_or_default().len();

    put_in_force(vec![accepts_what_was_asked_for_often()]);
    let by_the_fit = filled(&sure).await;
    assert_eq!((by_the_fit.len(), calls().await), (6, 0));
    assert!(by_the_fit[&910_000] > 0.9 && by_the_fit[&910_001] < 0.1);

    assert!(
        in_force(&one_answerer(&decider, &with_a_miss), &with_a_miss)
            .accept
            .is_empty(),
        "what the fit answered is no part of a list that today's model orders"
    );
    let by_the_model = filled(&with_a_miss).await;
    assert_eq!(by_the_model.len(), 7);
    assert!(
        by_the_model
            .values()
            .all(|chance| (chance - BY_THE_MODEL).abs() < 1e-9)
    );
    assert_eq!(calls().await, 2);

    assert_eq!(filled(&sure).await, by_the_fit);
    put_in_force(Vec::new());
    assert!(
        in_force(&one_answerer(&decider, &sure), &sure)
            .accept
            .is_empty()
    );
    persist.pool().close().await;
    db.cleanup().await
}
