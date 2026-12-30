use std::collections::{BTreeMap, BTreeSet};

use chrono::Utc;
use serde_json::{Value, json};
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::case::{Case, cases_of};
use super::cycle::{Step, Terms, learn_from_new_evidence};
use super::draw::wanted;
use super::made_up_cases::{answered_by_todays_model, day, yes_no};
use super::replay::{Composer, Rebuilder, install, install_rebuilders};
use super::run_store::questions;
use super::{NewExample, digest_of, made_from, origin_there, upsert_examples};
use crate::llm::decisions::Answer;
use crate::settings::SettingsOverlay;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::TestDb;
use crate::store::persistence::test_support::seed::seed_project;

const POINT: &str = "prod_detect";

fn always_no(answers: &BTreeMap<String, Answer>, _: &Value) -> Option<String> {
    answers
        .get("right")
        .and_then(Answer::noul)
        .map(|noul| (noul > 0.9).to_string())
}

fn the_ask() -> Value {
    json!({
        "state": {"text": "a case", "_learning": {"right": {"signal": 1}}},
        "questions": {"right": {
            "type": "noul", "instructions": "Is it?", "criteria": {"true": "Yes.", "false": "No."},
        }},
    })
}

fn its_text_or_only_a_digest(at: usize) -> Value {
    let ask = the_ask();
    if at.is_multiple_of(2) {
        return ask;
    }
    json!({"digest": digest_of(&ask["state"], &ask["questions"])})
}

fn examples_without_todays_answer(session: i64) -> Vec<NewExample> {
    let later = Utc::now() - day(61);
    yes_no(600, 0.6)
        .into_iter()
        .enumerate()
        .map(|(at, row)| NewExample {
            point: POINT.to_owned(),
            variant: "v1".to_owned(),
            axis: "right".to_owned(),
            source_key: row.item_key.clone(),
            item_key: row.item_key,
            group_key: row.group_key,
            session_id: None,
            decided_at: row.decided_at + later,
            available_at: row.known_at + later,
            features: row.features,
            target: row.target,
            incumbent: None,
            ask: Some(made_from(
                its_text_or_only_a_digest(at),
                [origin_there("session", session)],
            )),
            writer: row.writer,
            source: row.source,
            source_version: 1,
        })
        .collect()
}

#[test]
fn wanted_draws_a_fixed_number_and_the_same_ones_each_time() {
    let cases = cases_of(&yes_no(900, 0.6), &BTreeSet::new()).usable;
    let mut open: Vec<Case> = cases.clone();
    for case in &mut open {
        case.incumbent = None;
    }
    let (test, calibration) = open.split_at(600);
    let (test, calibration): (Vec<&Case>, Vec<&Case>) =
        (test.iter().collect(), calibration.iter().collect());

    let drawn = wanted(&test, &calibration);

    assert_eq!(drawn.len(), 400);
    assert_eq!(drawn, wanted(&test, &calibration));
    let answered: Vec<&Case> = cases.iter().collect();
    assert!(wanted(&answered, &answered).is_empty());
}

pub(super) async fn a_session(persist: &PersistHandle) -> anyhow::Result<i64> {
    let project = seed_project(persist.pool(), "/a").await?;
    Ok(sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES (gen_random_uuid(), $1, now(), now()) RETURNING id",
    )
    .bind(project)
    .fetch_one(persist.pool())
    .await?)
}

async fn a_source_and_its_policy(persist: &PersistHandle) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO decisions.learning_sources
                (point, source, version, writer, role, observes, reason, whole_point)
         VALUES ($1, 'receipt', 1, 'session', 'fit', 'a test event', 'a test', true)",
    )
    .bind(POINT)
    .execute(persist.pool())
    .await?;
    sqlx::query(
        "INSERT INTO decisions.learning_policies (point, protected, cutoffs)
         VALUES ($1, '{true}', '{\"*\": 0}')",
    )
    .bind(POINT)
    .execute(persist.pool())
    .await?;
    Ok(())
}

async fn every_replay_was_compared(persist: &PersistHandle, replays: i64) -> anyhow::Result<()> {
    let composition: Value = sqlx::query_scalar(
        "SELECT metrics -> 'composition' FROM decisions.learning_runs ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(persist.pool())
    .await?;
    assert_eq!(composition["read_as_the_caller_does"], replays);
    assert_eq!(composition["answered_before"], replays);
    let built_again: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM decisions.learning_replays r
           LEFT JOIN decisions.learning_texts t ON t.example_id = r.example_id
          WHERE t.ask IS NULL",
    )
    .fetch_one(persist.pool())
    .await?;
    assert_ne!(built_again, 0);
    assert_eq!(composition["texts_built_again"], built_again);
    Ok(())
}

#[tokio::test]
async fn cases_mike_never_answered_are_put_to_todays_model_before_the_comparison()
-> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let persist = db.persist().await?;
    let server = MockServer::start().await;
    let likely = json!([{"token": "no", "logprob": -0.01}, {"token": "yes", "logprob": -5.0}]);
    Mock::given(path("/v1/systemone"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "model": "small-1",
            "choices": [{"logprobs": {"content": [{"top_logprobs": likely}]}}],
            "usage": {"prompt_tokens": 40},
        })))
        .mount(&server)
        .await;
    let overlay = SettingsOverlay {
        decisions_local_url: server.uri(),
        decisions_local_model: "small-1".to_owned(),
        ..SettingsOverlay::default()
    };
    install(vec![Composer {
        point: POINT,
        axis: "right",
        version: 1,
        effective: always_no,
    }]);
    install_rebuilders(vec![Rebuilder {
        source: "receipt",
        source_version: 1,
        rebuild: |_, _| Box::pin(async { Ok(Some(the_ask())) }),
    }]);
    a_source_and_its_policy(&persist).await?;
    let session = a_session(&persist).await?;
    upsert_examples(&persist, &examples_without_todays_answer(session)).await?;
    let asked = questions(&persist).await?.remove(0);

    answered_by_todays_model(&persist, &asked, &overlay).await?;
    let terms = Terms {
        overlay: &overlay,
        missing_evidence: None,
        now: chrono::Utc::now(),
    };
    let elsewhere = SettingsOverlay {
        decisions_local_url: "http://192.0.2.7:11437".to_owned(),
        semantic_allow_remote_embedding: true,
        ..overlay.clone()
    };
    let not_here = Terms {
        overlay: &elsewhere,
        ..terms
    };
    let (step, reason) = learn_from_new_evidence(&persist, &asked, &not_here).await?;
    assert_eq!(step, Step::Activated, "it does not wait: {reason}");
    let missing: String = sqlx::query_scalar(
        "SELECT metrics ->> 'todays_answers_missing' FROM decisions.learning_runs",
    )
    .fetch_one(persist.pool())
    .await?;
    assert!(missing.contains("only the machine it runs on"), "{missing}");
    sqlx::query("DELETE FROM decisions.learning_activations")
        .execute(persist.pool())
        .await?;
    sqlx::query("DELETE FROM decisions.learning_runs")
        .execute(persist.pool())
        .await?;
    let terms = Terms {
        overlay: &overlay,
        ..not_here
    };
    let (step, reason) = learn_from_new_evidence(&persist, &asked, &terms).await?;
    assert_eq!(step, Step::Activated, "{reason}");
    let (replays, no): (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE answer = 'false') FROM decisions.learning_replays",
    )
    .fetch_one(persist.pool())
    .await?;
    assert!(
        replays >= 60 && replays == no,
        "{replays} replays, {no} of them no"
    );
    every_replay_was_compared(&persist, replays).await?;
    let requests = server.received_requests().await.unwrap_or_default();
    let leaked = requests
        .iter()
        .any(|request| String::from_utf8_lossy(&request.body).contains("_learning"));
    assert!(!leaked);
    persist.pool().close().await;
    db.cleanup().await
}

pub(super) async fn check_rule_incumbents(
    persist: &PersistHandle,
    fixture: &NewExample,
) -> anyhow::Result<()> {
    use super::evidence_store::evidence;
    use super::replay::todays;
    use super::run_store::Asked;
    use crate::llm::decisions::point::noul;
    let asked = Asked {
        point: "log_group".into(),
        variant: "log_group_template_v1".into(),
        axis: "same".into(),
        newest_example: 0,
    };
    let today = todays(&asked, &SettingsOverlay::default());
    assert!(today.model.starts_with("rule/default@"));
    assert!(today.as_replayed.is_empty());
    let examples = ["default", "fit", "explicit", "old", "other_host"].map(|key| NewExample {
        axis: asked.axis.clone(),
        item_key: key.to_owned(),
        source_key: format!("rule:{key}"),
        group_key: key.to_owned(),
        incumbent: Some("true".into()),
        ..fixture.clone()
    });
    upsert_examples(persist, &examples).await?;
    sqlx::query(include_str!("sql/direct_for_tests.sql"))
        .bind(&asked.point)
        .bind(&asked.variant)
        .bind(&asked.axis)
        .bind(json!({"same":noul("Same?", "yes", "no")}))
        .bind(format!("{}+sibling_fit", today.model))
        .bind(persist.host_machine())
        .execute(persist.pool())
        .await?;
    let rows = evidence(persist, &asked, &today, false).await?;
    assert_eq!(rows.len(), examples.len());
    for row in rows {
        assert!(row.replayed.is_none());
        if matches!(row.item_key.as_str(), "default" | "other_host") {
            assert_eq!(row.incumbent.as_deref(), Some("true"));
            assert_eq!(row.answerer.as_ref(), Some(&today.model));
        } else {
            assert_eq!(row.incumbent, None, "{}", row.item_key);
            assert_eq!(row.answerer, None);
        }
    }
    Ok(())
}
