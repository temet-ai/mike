use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{Duration, Utc};
use serde_json::json;

use super::learning::{Studied, Which};
use super::sources::{self, Collected};
use super::worker::{Pass, learning_pass};
use crate::config::ProxyConfig;
use crate::feature_toggles::FeatureToggles;
use crate::llm::decisions::learning::{NewExample, Step, upsert_examples};
use crate::state::AppState;
use crate::store::persistence::{PersistError, PersistHandle};
use crate::store::test_support::TestDb;

const CASES: i64 = 600;

fn example(n: i64) -> NewExample {
    let signal = (n * 37 % 100) as f64 / 100.0;
    let is_right = (signal > 0.5) != (n % 17 == 0);
    let decided_at = Utc::now() - Duration::hours(24 * 60 * (CASES - n) / CASES);
    NewExample {
        point: "a_point".to_owned(),
        variant: "a_point_v1".to_owned(),
        axis: "right".to_owned(),
        item_key: format!("case:{n}"),
        group_key: format!("task:{n}"),
        session_id: None,
        decided_at,
        available_at: decided_at,
        features: json!({"signal": signal}),
        target: is_right.to_string(),
        incumbent: Some((is_right != (n % 3 == 0)).to_string()),
        ask: None,
        writer: "code".to_owned(),
        source: "receipt".to_owned(),
        source_version: 1,
        source_key: format!("event:{n}"),
    }
}

static ONE_SOURCE_FAILS: AtomicBool = AtomicBool::new(true);

async fn collect(persist: &PersistHandle) -> Collected {
    let mut collected = Collected::default();
    collected.source("another source", &["another_point"], Err(broken()));
    collected.source("receipts", &["a_point"], examples(persist).await);
    collected
}

fn broken() -> PersistError {
    PersistError::DataInvariant("one source failed".to_owned())
}

async fn examples(persist: &PersistHandle) -> Result<(), PersistError> {
    let examples: Vec<NewExample> = (0..CASES).map(example).collect();
    upsert_examples(persist, &examples).await?;
    if ONE_SOURCE_FAILS.load(Ordering::SeqCst) {
        return Err(broken());
    }
    Ok(())
}

async fn fitted(persist: &PersistHandle) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(artifact_id) FROM decisions.learning_runs")
            .fetch_one(persist.pool())
            .await?,
    )
}

#[tokio::test]
async fn learning_pass_fits_only_on_whole_evidence_and_stops_when_the_setting_is_off()
-> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let persist = db.persist().await?;
    sqlx::query(
        "INSERT INTO decisions.learning_sources
                (point, source, version, writer, role, observes, reason, whole_point)
         VALUES ('a_point', 'receipt', 1, 'code', 'fit', 'a test event', 'a test', true)",
    )
    .execute(persist.pool())
    .await?;
    sqlx::query(
        "INSERT INTO decisions.learning_policies (point, cutoffs) VALUES ('a_point', '{\"*\": 0}')",
    )
    .execute(persist.pool())
    .await?;
    sources::install(|persist| Box::pin(collect(persist)));
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist.clone());
    state.in_force.set_toggles(FeatureToggles {
        decisions: true,
        ..FeatureToggles::default()
    });
    let mut studied = Studied::default();

    let mut in_part = Pass::default();
    learning_pass(&state, &persist, Which::Every, &mut studied, &mut in_part).await;
    assert_eq!(in_part.errors.len(), 2);
    assert_eq!(in_part.learning.count(Step::Waiting), 1);
    let mut woken = Pass::default();
    let which = Which::WithNewExamples;
    learning_pass(&state, &persist, which, &mut studied, &mut woken).await;
    assert_eq!(woken.learning.count(Step::Waiting), 1);
    assert_eq!(fitted(&persist).await?, 0, "its evidence was not whole");
    ONE_SOURCE_FAILS.store(false, Ordering::SeqCst);

    let mut first = Pass::default();
    learning_pass(&state, &persist, Which::Every, &mut studied, &mut first).await;
    assert_eq!(
        first.errors.len(),
        1,
        "the other point's source still fails"
    );
    assert_eq!(first.learning.count(Step::Kept), 1, "{first:?}");
    assert_eq!(fitted(&persist).await?, 1);

    let mut nothing_new = Pass::default();
    let which = Which::WithNewExamples;
    learning_pass(&state, &persist, which, &mut studied, &mut nothing_new).await;
    assert_eq!(nothing_new, Pass::default());

    state
        .in_force
        .set_shared_for_tests("decision_labels.fitted_models", json!(false));
    let mut switched_off = Pass::default();
    learning_pass(
        &state,
        &persist,
        Which::Every,
        &mut studied,
        &mut switched_off,
    )
    .await;
    assert_eq!(switched_off, Pass::default());
    assert_eq!(fitted(&persist).await?, 1);
    persist.pool().close().await;
    db.cleanup().await
}
