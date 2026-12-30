use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

use super::learning::{LearningPass, Studied, Which};
use super::sources::{self, Collected};
use super::worker::{Pass, learning_pass};
use crate::config::ProxyConfig;
use crate::feature_toggles::FeatureToggles;
use crate::lesson_use::examples::examples as settled;
use crate::lesson_use::sync::{VARIANT, rows_of};
use crate::lesson_use::test_data::{at, evidence, receipt, supply};
use crate::llm::decisions::learning::{NewExample, Step, upsert_examples};
use crate::state::AppState;
use crate::store::persistence::test_support::seed_project;
use crate::store::persistence::{PersistError, PersistHandle};
use crate::store::test_support::TestDb;

const CASES: i64 = 600;
const LESSON_CASES: i64 = 240;

fn example(n: i64) -> NewExample {
    let signal = (n * 37 % 100) as f64 / 100.0;
    let is_right = (signal > 0.5) != (n % 17 == 0);
    let decided_at = at(24 * 60 * n / CASES);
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
    collected.source("lessons", &["lesson_supply"], Ok(()));
    collected
}

fn broken() -> PersistError {
    PersistError::DataInvariant("one source failed".to_owned())
}

async fn examples(persist: &PersistHandle) -> Result<(), PersistError> {
    let examples: Vec<NewExample> = (0..CASES).map(example).collect();
    let synced = upsert_examples(persist, &examples).await?;
    assert_eq!(
        synced.revised, 0,
        "repeating the same collection changes no receipts"
    );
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

fn lesson_examples(session_of_the_first: i64) -> Vec<NewExample> {
    let given = |n: i64| {
        let verdict = match n % 3 {
            0 => "not_applicable",
            1 => "used",
            _ => "ignored",
        };
        let hours = 24 * 28 * n / LESSON_CASES;
        (supply(n, 7, n, hours), receipt(n, verdict, hours))
    };
    let rows: Vec<_> = (1..=LESSON_CASES).map(given).collect();
    settled(&evidence(&rows), at(24 * 29))
        .iter()
        .flat_map(rows_of)
        .map(|row| NewExample {
            session_id: (row.item_key == "supplied_item:1").then_some(session_of_the_first),
            ask: None,
            ..row
        })
        .collect()
}

async fn a_session(persist: &PersistHandle) -> anyhow::Result<i64> {
    let project = seed_project(persist.pool(), "/lessons").await?;
    Ok(sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES (gen_random_uuid(), $1, now(), now())
         RETURNING id",
    )
    .bind(project)
    .fetch_one(persist.pool())
    .await?)
}

async fn leave_out(persist: &PersistHandle, session: i64) -> anyhow::Result<()> {
    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('test', '{}', '{}', 'test') RETURNING id)
         INSERT INTO eval.population_exclusions (session_id, reason, import_batch_id)
         SELECT $1, 'scratch_project', batch.id FROM batch",
    )
    .bind(session)
    .execute(persist.pool())
    .await?;
    Ok(())
}

async fn may_be_compared_except_items_3_and_4(persist: &PersistHandle) -> anyhow::Result<()> {
    sqlx::query("DROP VIEW decisions.lesson_comparison_scope")
        .execute(persist.pool())
        .await?;
    sqlx::query(
        "CREATE VIEW decisions.lesson_comparison_scope AS
         SELECT id, CASE WHEN item_key IN ('supplied_item:3', 'supplied_item:4')
                         THEN 'prompt_origin' END AS reason
           FROM decisions.learning_evidence
          WHERE point = 'lesson_supply' AND variant = 'lesson_selection_v1'",
    )
    .execute(persist.pool())
    .await?;
    Ok(())
}

type Run = (String, String, Option<String>, bool, Option<Value>);

async fn runs_of_lessons(persist: &PersistHandle) -> anyhow::Result<Vec<Run>> {
    Ok(sqlx::query_as(
        "SELECT axis, decision, metrics ->> 'held_back',
                0 < ALL (ARRAY[cardinality(train_ids), cardinality(calibration_ids), cardinality(test_ids)]),
                counts -> 'ineligible'
           FROM decisions.learning_runs
          WHERE point = 'lesson_supply' AND variant = $1
          ORDER BY id",
    )
    .bind(VARIANT)
    .fetch_all(persist.pool())
    .await?)
}

async fn lessons_are_compared_but_never_put_in_force_and_still_withdrawn(
    state: &AppState,
    persist: &PersistHandle,
    studied: &mut Studied,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO decisions.learning_policies (point, cutoffs)
         VALUES ('lesson_supply', '{\"*\": 0}')",
    )
    .execute(persist.pool())
    .await?;
    let session = a_session(persist).await?;
    upsert_examples(persist, &lesson_examples(session)).await?;

    let new = Which::WithNewExamples;
    let mut without_supplies = Pass::default();
    learning_pass(state, persist, new, studied, &mut without_supplies).await;
    assert!(without_supplies.errors.is_empty(), "{without_supplies:?}");
    assert_eq!(without_supplies.learning.count(Step::Insufficient), 2);
    assert!(runs_of_lessons(persist).await?.is_empty());

    check_comparison_only(state, persist, studied).await?;
    check_refit_on_withdrawal(state, persist, studied, session).await
}

async fn check_comparison_only(
    state: &AppState,
    persist: &PersistHandle,
    studied: &mut Studied,
) -> anyhow::Result<()> {
    may_be_compared_except_items_3_and_4(persist).await?;
    let mut compared = Pass::default();
    learning_pass(state, persist, Which::Every, studied, &mut compared).await;
    assert_eq!(compared.learning.count(Step::Kept), 2, "{compared:?}");
    let held_back = Some("the lesson selector trains separately".to_owned());
    let run = |axis: &str, ineligible: Value| {
        let because = Some(json!({"prompt_origin": ineligible}));
        let decision = "kept".to_owned();
        (axis.to_owned(), decision, held_back.clone(), true, because)
    };
    let runs = [
        run("applicable", json!({"false": 1, "true": 1})),
        run("used", json!({"true": 1})),
    ];
    assert_eq!(runs_of_lessons(persist).await?, runs);
    let changed: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM decisions.learning_activations WHERE point = 'lesson_supply'),
                (SELECT count(*) FROM decisions.learning_replays),
                (SELECT count(*) FROM memory.lesson_selection_fits)",
    )
    .fetch_one(persist.pool())
    .await?;
    assert_eq!(changed, (0, 0, 0));
    Ok(())
}

async fn check_refit_on_withdrawal(
    state: &AppState,
    persist: &PersistHandle,
    studied: &mut Studied,
    session: i64,
) -> anyhow::Result<()> {
    let new = Which::WithNewExamples;
    leave_out(persist, session).await?;
    let mut unchanged = Pass::default();
    learning_pass(state, persist, new, studied, &mut unchanged).await;
    assert_eq!(unchanged.learning, LearningPass::default());
    assert!(unchanged.errors.is_empty(), "{unchanged:?}");
    let withdrawn: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM decisions.learning_examples WHERE variant = $1 AND withdrawn",
    )
    .bind(VARIANT)
    .fetch_one(persist.pool())
    .await?;
    assert_eq!(withdrawn, 2, "both answers of the session that is left out");

    let mut again = Pass::default();
    learning_pass(state, persist, new, studied, &mut again).await;
    assert_eq!(again.learning.count(Step::Kept), 2, "not a day later");
    Ok(())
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
    assert_eq!(first.learning.count(Step::Activated), 1, "{first:?}");
    assert_eq!(fitted(&persist).await?, 1);

    let mut nothing_new = Pass::default();
    let which = Which::WithNewExamples;
    learning_pass(&state, &persist, which, &mut studied, &mut nothing_new).await;
    assert_eq!(nothing_new, Pass::default());
    lessons_are_compared_but_never_put_in_force_and_still_withdrawn(&state, &persist, &mut studied)
        .await?;
    let fits = fitted(&persist).await?;
    assert_eq!(fits, 5, "one of the point and two of each lesson question");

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
    assert_eq!(fitted(&persist).await?, fits);
    persist.pool().close().await;
    db.cleanup().await
}
