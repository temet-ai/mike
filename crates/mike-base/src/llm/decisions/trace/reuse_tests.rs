use std::collections::BTreeMap;
use std::time::Duration;

use anyhow::Context as _;
use serde_json::{Value, json};
use uuid::Uuid;

use super::fixtures::{Stage, asks, stage, yes};
use crate::feature_toggles::FeatureToggles;
use crate::llm::decisions::Question;
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
use crate::mike_state::InForce;
use crate::settings::SettingsOverlay;

const DAY: Duration = Duration::from_secs(24 * 3600);
const SET: &str = "reuse_v1";

struct Case {
    state: Value,
    questions: BTreeMap<String, Question>,
}

impl Case {
    fn new() -> Self {
        Self {
            state: json!({ "task": format!("task {}", Uuid::new_v4()) }),
            questions: asks(&["q"]),
        }
    }

    async fn ask(&self, stage: &Stage, decider: &Decider) -> Asked {
        let asked = decider
            .ask(
                SET,
                self.state.clone(),
                self.questions.clone(),
                DecisionSubject::default(),
                json!({}),
            )
            .await;
        super::settled(&stage.persist).await;
        asked
    }

    async fn kept(&self, decider: &Decider, within: Duration) -> Option<Asked> {
        let subject = DecisionSubject::default();
        decider
            .reuse(SET, &self.state, &self.questions, &subject, within)
            .await
    }
}

#[tokio::test]
async fn another_points_answer_is_read_beside_it_and_never_as_its_own() -> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let (asking, answered) = (
        stage.decider("reuse_asking"),
        stage.decider("reuse_answered"),
    );
    let case = Case::new();
    stage.answers(200, json!({ "q": yes(0.7) })).await;
    case.ask(&stage, &answered).await;
    assert!(case.kept(&asking, DAY).await.is_none());
    let beside = asking
        .beside("reuse_answered")
        .context("the other point is on")?;
    let read = case.kept(&beside, DAY).await;
    assert_eq!(read.and_then(|asked| asked.noul("q")), Some(0.7));
    let mut settings = SettingsOverlay::default();
    settings
        .decisions_point_modes
        .insert("reuse_answered".to_owned(), "off".to_owned());
    let in_force = InForce::new(FeatureToggles::default(), settings);
    stage.persist.attach_in_force(&in_force);
    assert!(asking.beside("reuse_answered").is_none(), "it is off now");
    assert!(asking.beside("reuse_another").is_some());
    Ok(())
}

#[tokio::test]
async fn other_facts_failed_calls_and_old_answers_are_not_used_again() -> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let decider = stage.decider("reuse_again");
    let (failed, answered, other) = (Case::new(), Case::new(), Case::new());
    stage.answers(400, json!({})).await;
    assert!(failed.ask(&stage, &decider).await.failed());
    stage.answers(200, json!({ "q": yes(0.7) })).await;
    let record = answered.ask(&stage, &decider).await.record_id;
    assert!(failed.kept(&decider, DAY).await.is_none());
    assert!(other.kept(&decider, DAY).await.is_none());
    assert!(answered.kept(&decider, DAY).await.is_some());
    sqlx::query(
        "UPDATE decisions.records SET created_at = now() - interval '48 hours' WHERE id = $1",
    )
    .bind(record)
    .execute(stage.persist.pool())
    .await?;
    assert!(answered.kept(&decider, DAY).await.is_none());
    assert!(answered.kept(&decider, DAY * 7).await.is_some());
    Ok(())
}

#[tokio::test]
async fn an_answer_is_found_again_while_its_row_is_still_being_written() -> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    stage.answers(200, json!({ "q": yes(0.8) })).await;
    let (decider, case) = (stage.decider("reuse_at_once"), Case::new());
    let subject = DecisionSubject::default();
    let (state, questions) = (case.state.clone(), case.questions.clone());
    let first = decider.ask(SET, state, questions, subject, json!({})).await;
    let again = case.kept(&decider, DAY).await.context("it was asked")?;
    assert_eq!(again.reused_record_id, first.record_id);
    Ok(())
}
