use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::llm::decisions::learning::cutoffs::Cutoffs;
use crate::llm::decisions::learning::model::{Input, Kind, Model};
use crate::llm::decisions::learning::run_store::{Applied, Asked as AskedQuestion, applied};
use crate::llm::decisions::learning::{put_in_force_by_hand, served};
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::{trace, typed_stub};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_fitted_model};

const QUESTION_SET: &str = "docs_agent_v1";
const OPEN: [&str; 2] = ["architecture", "guides"];
const RUN: Uuid = Uuid::from_u128(7);

fn about(category: &str) -> AskedQuestion {
    AskedQuestion {
        point: DOCS_AGENT.to_owned(),
        variant: QUESTION_SET.to_owned(),
        axis: category.to_owned(),
        newest_example: 0,
    }
}

fn needed_when_most_of_the_change_is_there() -> Model {
    Model {
        kind: Kind::YesNo,
        inputs: vec![Input {
            name: "share_of_change".to_owned(),
            always: true,
            low: 0.0,
            high: 1.0,
            spread: 1.0,
        }],
        answers: Vec::new(),
        weights: vec![vec![40.0]],
        base: vec![-20.0],
        temperature: 1.0,
        decides_from: 0.6,
        cutoffs: Cutoffs::of(&[("true", YES_AT), ("false", 1.0 - YES_AT)]),
    }
}

async fn kept(persist: &PersistHandle, category: &str) -> anyhow::Result<i64> {
    let model = needed_when_most_of_the_change_is_there();
    seed_fitted_model(persist.pool(), (DOCS_AGENT, QUESTION_SET, category), &model).await
}

async fn put_in_force(
    persist: &PersistHandle,
    category: &str,
    artifact: Option<i64>,
) -> anyhow::Result<()> {
    anyhow::ensure!(put_in_force_by_hand(persist, &about(category), artifact, "a test").await?);
    served::reload(persist).await?;
    Ok(())
}

fn asked_by_the_script(commit: &str) -> AskRequest {
    let questions = OPEN
        .iter()
        .map(|name| ((*name).to_owned(), noul(name, "needed", "not needed")))
        .collect();
    AskRequest {
        point: DOCS_AGENT.to_owned(),
        question_set: QUESTION_SET.to_owned(),
        state: json!({
            "changed_files": ["crates/mike/src/lib.rs"],
            "_learning": {
                "architecture": {"share_of_change": 1.0},
                "guides": {"share_of_change": 0.0},
            },
        }),
        questions,
        settled: BTreeMap::from([("schema".to_owned(), false)]),
        commit: Some(commit.to_owned()),
        run: Some(RUN),
        cut: Vec::new(),
    }
}

async fn model_that_wants_every_document() -> MockServer {
    let server = MockServer::start().await;
    let yes = json!({"type": "noul", "noul": 0.9});
    let body = json!({
        "model": "small-1",
        "answers": {"architecture": yes, "guides": yes},
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.0}
    });
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(&server)
        .await;
    server
}

fn guides_in(answer: &AskAnswer) -> Option<f64> {
    answer.answers.as_ref()?["guides"]["noul"].as_f64()
}

#[tokio::test]
async fn fitted_models_answer_the_script_are_measured_and_taken_back() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = model_that_wants_every_document().await;
    let overlay = typed_stub::overlay(&server.uri());
    let decider = Decider::with_mode(&persist, &overlay, DOCS_AGENT, DecisionMode::On);
    let calls = async || server.received_requests().await.map_or(0, |all| all.len());
    let mut artifacts = Vec::new();
    for category in OPEN {
        let artifact = kept(&persist, category).await?;
        put_in_force(&persist, category, Some(artifact)).await?;
        artifacts.push(artifact);
    }

    let fitted = ask(&decider, QUESTION_SET, asked_by_the_script("abc1234")).await;
    assert_eq!(fitted.answered_by.as_deref(), Some(FITTED));
    assert!(guides_in(&fitted).is_some_and(|chance| chance < YES_AT));
    assert_eq!(calls().await, 0, "no model is called");
    trace::settled(&persist).await;
    assert!(
        applied(&persist, &about("guides"), artifacts[1], false)
            .await?
            .is_empty(),
        "nobody knows yet what was right"
    );
    sqlx::query(
        "INSERT INTO decisions.learning_examples
                (point, variant, axis, item_key, group_key, decided_at, available_at,
                 features, target, writer, source, source_key, revision)
         SELECT $1, $2, axis, 'commit:abc1234/' || axis, 'abc1234', now(), now(),
                '{}', target, 'code', 'seeded', 'observed:' || axis, 1
           FROM (VALUES ('guides', 'false'), ('architecture', 'true')) v(axis, target)",
    )
    .bind(DOCS_AGENT)
    .bind(QUESTION_SET)
    .execute(persist.pool())
    .await?;
    let left_alone = Applied {
        item_key: "commit:abc1234/guides".to_owned(),
        answer: "false".to_owned(),
        acted_on: Some("false".to_owned()),
    };
    let in_use = applied(&persist, &about("guides"), artifacts[1], false).await?;
    assert_eq!(in_use, [left_alone]);

    let wanted = async || applied(&persist, &about("architecture"), artifacts[0], false).await;
    assert!(
        wanted().await?.is_empty(),
        "nobody has said that it was used"
    );
    let went_on = |run| WentOn {
        run,
        categories: vec!["architecture".to_owned()],
    };
    assert_eq!(confirmed(&persist, &went_on(Uuid::from_u128(8))).await?, 0);
    assert_eq!(confirmed(&persist, &went_on(RUN)).await?, 1);
    let updated = Applied {
        item_key: "commit:abc1234/architecture".to_owned(),
        answer: "true".to_owned(),
        acted_on: Some("true".to_owned()),
    };
    assert_eq!(wanted().await?, [updated]);

    for category in OPEN {
        put_in_force(&persist, category, None).await?;
    }
    let after = ask(&decider, QUESTION_SET, asked_by_the_script("def5678")).await;
    assert_eq!(after.answered_by.as_deref(), Some(decider.model()));
    assert_eq!(guides_in(&after), Some(0.9));
    assert_eq!(calls().await, 1);
    sqlx::query("UPDATE decisions.learning_sources SET version = 2 WHERE point = $1")
        .bind(DOCS_AGENT)
        .execute(persist.pool())
        .await?;
    let guides = about("guides");
    assert!(
        put_in_force_by_hand(&persist, &guides, Some(artifacts[1]), "again").await?,
        "a newer extractor does not take away what was learned"
    );
    persist.pool().close().await;
    db.cleanup().await
}
