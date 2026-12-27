use chrono::{Duration, Utc};
use serde_json::json;
use tokio::sync::MutexGuard;

use super::case::Evidence;
use super::cycle::{Step, Terms, learn_from_new_evidence, put_in_force_by_hand};
use super::evidence_store::evidence;
use super::made_up_cases::{alone_with_the_models_in_force, answered_by_todays_model, yes_no};
use super::replay::todays;
use super::run_store::{Asked, in_force, is_used_live, questions, stands};
use super::served::{Reloaded, reload, served, stop};
use super::{NewExample, upsert_examples, withdraw_examples};
use crate::settings::SettingsOverlay;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDb, TestDbHandle};

const POINT: &str = "log_group";
const VARIANT: &str = "log_group_template_v1";
const AXIS: &str = "right";

fn example(row: &Evidence) -> NewExample {
    NewExample {
        point: POINT.to_owned(),
        variant: VARIANT.to_owned(),
        axis: AXIS.to_owned(),
        item_key: row.item_key.clone(),
        group_key: row.group_key.clone(),
        session_id: None,
        decided_at: row.decided_at,
        available_at: row.known_at,
        features: row.features.clone(),
        target: row.target.clone(),
        incumbent: row.incumbent.clone(),
        ask: None,
        writer: row.writer.clone(),
        source: row.source.clone(),
        source_version: row.source_version,
        source_key: row.item_key.clone(),
    }
}

pub struct World {
    db: TestDbHandle,
    pub persist: PersistHandle,
    pub examples: Vec<NewExample>,
    overlay: SettingsOverlay,
    _alone: MutexGuard<'static, ()>,
}

impl World {
    pub async fn with_evidence() -> anyhow::Result<Option<Self>> {
        let Some(world) = Self::before_timings().await? else {
            return Ok(None);
        };
        world.add_timings().await?;
        Ok(Some(world))
    }

    async fn before_timings() -> anyhow::Result<Option<Self>> {
        let Some(factory) = TestDb::bootstrap().await? else {
            return Ok(None);
        };
        let alone = alone_with_the_models_in_force().await;
        let db = factory.acquire_isolated().await?;
        let persist = db.persist().await?;
        sqlx::query(
            "INSERT INTO decisions.learning_sources
                    (point, source, version, writer, role, observes, reason, whole_point)
             VALUES ($1, 'receipt', 1, 'session', 'fit', 'a test event', 'a test', true)",
        )
        .bind(POINT)
        .execute(persist.pool())
        .await?;
        sqlx::query(
            "INSERT INTO decisions.learning_policies (point, cutoffs) VALUES ($1, '{\"*\": 0}')",
        )
        .bind(POINT)
        .execute(persist.pool())
        .await?;
        let examples: Vec<NewExample> = yes_no(600, 0.6).iter().map(example).collect();
        upsert_examples(&persist, &examples).await?;
        let overlay = SettingsOverlay::default();
        answered_by_todays_model(&persist, &asked(), &overlay).await?;
        Ok(Some(Self {
            db,
            persist,
            examples,
            overlay,
            _alone: alone,
        }))
    }

    async fn add_timings(&self) -> anyhow::Result<()> {
        let revision = super::speed::revision(&asked(), &self.overlay)
            .ok_or_else(|| anyhow::anyhow!("missing revision"))?;
        let question = crate::llm::decisions::point::noul("Right?", "yes", "no");
        let decided = usize::from(served(POINT, VARIANT, AXIS).is_some());
        let timing = json!({
            "remaining": 2, "decided": decided, "full_fallback": true,
            "lookup_us": 5, "fallback_us": 180000, "elapsed_us": 190000
        });
        sqlx::query(include_str!("timed_for_tests.sql"))
            .bind(POINT)
            .bind(VARIANT)
            .bind(AXIS)
            .bind(json!({(AXIS):question, "other":question}))
            .bind(timing)
            .bind(revision)
            .bind(self.persist.host_machine())
            .execute(self.persist.pool())
            .await?;
        Ok(())
    }

    pub async fn learn(&self) -> anyhow::Result<(Step, String)> {
        self.learn_on(true, true).await
    }

    pub async fn apply(
        &self,
        artifact: i64,
        items: &[NewExample],
        answer: &str,
    ) -> anyhow::Result<()> {
        self.use_answer(artifact, items, (answer, None, None)).await
    }

    pub async fn use_answer(
        &self,
        artifact: i64,
        items: &[NewExample],
        (answer, acted_on, overridden_by): (&str, Option<bool>, Option<&str>),
    ) -> anyhow::Result<()> {
        let keys: Vec<String> = items.iter().map(|item| item.item_key.clone()).collect();
        sqlx::query(include_str!("applied_for_tests.sql"))
            .bind(artifact)
            .bind(&keys)
            .bind(answer)
            .bind(POINT)
            .bind(VARIANT)
            .bind(AXIS)
            .bind(acted_on.map(serde_json::Value::Bool))
            .bind(overridden_by)
            .execute(self.persist.pool())
            .await?;
        Ok(())
    }

    pub async fn learn_on(
        &self,
        decisions_are_on: bool,
        evidence_is_whole: bool,
    ) -> anyhow::Result<(Step, String)> {
        let asked = questions(&self.persist).await?;
        let [asked] = asked.as_slice() else {
            anyhow::bail!("one question expected, not {}", asked.len());
        };
        let terms = Terms {
            overlay: &self.overlay,
            decisions_are_on,
            missing_evidence: (!evidence_is_whole).then_some("receipts could not be read"),
            now: Utc::now(),
        };
        let run = learn_from_new_evidence(&self.persist, asked, &terms);
        Ok(super::speed::FIXTURE_LOOKUP_MICROS.scope(100, run).await?)
    }

    async fn reload(&self) -> anyhow::Result<Reloaded> {
        Ok(reload(&self.persist).await?)
    }

    async fn runs(&self) -> anyhow::Result<i64> {
        Ok(
            sqlx::query_scalar("SELECT count(*) FROM decisions.learning_runs")
                .fetch_one(self.persist.pool())
                .await?,
        )
    }

    async fn causes(&self) -> anyhow::Result<Vec<String>> {
        Ok(
            sqlx::query_scalar("SELECT cause FROM decisions.learning_activations ORDER BY id")
                .fetch_all(self.persist.pool())
                .await?,
        )
    }

    pub async fn close(self) -> anyhow::Result<()> {
        self.persist.pool().close().await;
        self.db.cleanup().await
    }
}

pub fn asked() -> Asked {
    Asked {
        point: POINT.to_owned(),
        variant: VARIANT.to_owned(),
        axis: AXIS.to_owned(),
        newest_example: 0,
    }
}

#[tokio::test]
async fn new_evidence_is_fitted_served_and_fitted_again_once_it_is_corrected() -> anyhow::Result<()>
{
    let Some(world) = World::before_timings().await? else {
        return Ok(());
    };
    let (step, _) = world.learn_on(true, false).await?;
    assert_eq!((step, world.runs().await?), (Step::Waiting, 0));
    let (step, reason) = world.learn_on(false, true).await?;
    assert_eq!(step, Step::Kept);
    assert!(
        reason.starts_with("it passed, but the point is switched off"),
        "{reason}"
    );
    assert_eq!(world.learn_on(false, true).await?.0, Step::Unchanged);

    let (step, reason) = world.learn().await?;
    assert_eq!(step, Step::Kept, "{reason}");
    assert!(
        reason.contains("waiting for comparable timings"),
        "{reason}"
    );
    assert!(in_force(&world.persist, &asked()).await?.is_none());
    assert_eq!(world.learn().await?.0, Step::Unchanged);
    assert_eq!(world.runs().await?, 2);

    world.add_timings().await?;
    let (step, reason) = world.learn().await?;
    assert_eq!(step, Step::Activated, "{reason}");
    assert_eq!(world.learn().await?.0, Step::Unchanged);
    assert_eq!(world.runs().await?, 3);
    let speed: serde_json::Value = sqlx::query_scalar(
        "SELECT metrics->'speed' FROM decisions.learning_runs ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(world.persist.pool())
    .await?;
    assert_eq!(speed["fit_only"]["p95_us"], 100);
    assert_eq!(speed["overlaid"], 30);
    assert_eq!(speed["fully_fitted"], 0);
    assert!(
        speed["saving_low_us"]
            .as_f64()
            .is_some_and(|low| low <= 0.0)
    );

    let loaded = world.reload().await?;
    assert_eq!((loaded.in_force, loaded.refused), (1, 0));
    let first = served(POINT, VARIANT, AXIS).ok_or_else(|| anyhow::anyhow!("not served"))?;
    let reported: (i64, String) =
        sqlx::query_as("SELECT artifact_id, status FROM decisions.learning_loads")
            .fetch_one(world.persist.pool())
            .await?;
    assert_eq!(reported, (first.artifact_id, "loaded".to_owned()));

    world.add_timings().await?;
    withdraw_examples(&world.persist, &[world.examples[0].key()]).await?;
    let (step, reason) = world.learn().await?;
    assert_eq!(step, Step::Activated, "{reason}");
    assert!(world.reload().await?.changed);
    let second = served(POINT, VARIANT, AXIS).ok_or_else(|| anyhow::anyhow!("not served"))?;
    assert_ne!(first.artifact_id, second.artifact_id);
    let source = in_force(&world.persist, &asked())
        .await?
        .ok_or_else(|| anyhow::anyhow!("nothing in force"))?;
    let still_there: i64 =
        sqlx::query_scalar("SELECT count(*) FROM decisions.learning_evidence WHERE id = ANY($1)")
            .bind(&source.learned_from)
            .fetch_one(world.persist.pool())
            .await?;
    assert_eq!(usize::try_from(still_there)?, source.learned_from.len());

    stop(&world.persist).await?;
    assert_eq!(served(POINT, VARIANT, AXIS), None);
    world.close().await
}

#[tokio::test]
async fn a_corrupt_a_worse_and_an_unwanted_model_are_each_taken_back() -> anyhow::Result<()> {
    let Some(world) = World::with_evidence().await? else {
        return Ok(());
    };
    let (step, reason) = world.learn().await?;
    assert_eq!(step, Step::Activated, "{reason}");
    world.reload().await?;
    let good = served(POINT, VARIANT, AXIS).ok_or_else(|| anyhow::anyhow!("not served"))?;

    sqlx::query(
        "UPDATE decisions.learning_artifacts SET model = jsonb_set(model, '{temperature}', '9')",
    )
    .execute(world.persist.pool())
    .await?;
    let refused = world.reload().await?;
    assert_eq!(
        (refused.in_force, refused.refused, refused.changed),
        (1, 1, false)
    );
    assert_eq!(served(POINT, VARIANT, AXIS), Some(good.clone()));
    assert_eq!(world.learn().await?.0, Step::TakenBack);
    assert_eq!(world.reload().await?.in_force, 0);
    let status: String = sqlx::query_scalar("SELECT status FROM decisions.learning_loads")
        .fetch_one(world.persist.pool())
        .await?;
    assert_eq!(status, "stopped");

    sqlx::query("UPDATE decisions.learning_artifacts SET model = $1")
        .bind(serde_json::to_value(&good.model)?)
        .execute(world.persist.pool())
        .await?;
    assert!(put_in_force_by_hand(&world.persist, &asked(), Some(good.artifact_id), "again").await?);
    let soon = Utc::now() + Duration::hours(1);
    let wrong: Vec<NewExample> = (0..40)
        .map(|n| {
            let mut later = world.examples[n].clone();
            later.item_key = format!("later:{n}");
            later.source_key = later.item_key.clone();
            later.group_key = format!("session:later:{n}");
            later.decided_at = soon + Duration::minutes(n as i64);
            later.available_at = later.decided_at;
            later.features = json!({"signal": 0.99, "noise": 0.5, "always": 1.0});
            later.target = "false".to_owned();
            later
        })
        .collect();
    upsert_examples(&world.persist, &wrong).await?;
    let (step, reason) = world.learn_on(true, false).await?;
    assert_eq!(step, Step::Waiting, "never applied, so no harm: {reason}");
    world.apply(good.artifact_id, &wrong, "true").await?;
    let rows = evidence(
        &world.persist,
        &asked(),
        &todays(&asked(), &world.overlay),
        false,
    )
    .await?;
    let kept = |id: &str| {
        rows.iter()
            .find(|row| row.item_key == id)
            .map(|row| row.incumbent.is_some())
    };
    assert_eq!((kept("later:1"), kept("case:1")), (Some(false), Some(true)));
    let (step, reason) = world.learn_on(true, false).await?;
    assert_eq!(step, Step::TakenBack, "{reason}");
    assert!(reason.contains("in use its mistakes cost"), "{reason}");

    assert!(put_in_force_by_hand(&world.persist, &asked(), Some(good.artifact_id), "again").await?);
    assert!(put_in_force_by_hand(&world.persist, &asked(), None, "not wanted").await?);
    assert!(!put_in_force_by_hand(&world.persist, &asked(), None, "not wanted").await?);
    let keys: Vec<_> = wrong.iter().map(NewExample::key).collect();
    withdraw_examples(&world.persist, &keys).await?;
    let mut more = world.examples[..30].to_vec();
    for (n, example) in more.iter_mut().enumerate() {
        example.item_key = format!("more:{n}");
        example.source_key = example.item_key.clone();
        example.group_key = example.item_key.clone();
    }
    upsert_examples(&world.persist, &more).await?;
    let (step, reason) = world.learn().await?;
    assert_eq!(step, Step::Kept, "{reason}");
    assert!(reason.contains("taken out by hand"), "{reason}");
    assert_eq!(
        world.causes().await?,
        [
            "better",
            "unreadable",
            "by_hand",
            "worse_in_use",
            "by_hand",
            "by_hand"
        ]
    );
    world.close().await
}

#[tokio::test]
async fn a_model_whose_evidence_went_answers_nowhere_and_nobody_can_bring_it_back()
-> anyhow::Result<()> {
    let Some(world) = World::with_evidence().await? else {
        return Ok(());
    };
    let (step, reason) = world.learn().await?;
    assert_eq!(step, Step::Activated, "{reason}");
    world.reload().await?;
    let model = served(POINT, VARIANT, AXIS).ok_or_else(|| anyhow::anyhow!("not served"))?;
    let id = Some(model.artifact_id);
    assert!(put_in_force_by_hand(&world.persist, &asked(), None, "a pause").await?);
    assert!(put_in_force_by_hand(&world.persist, &asked(), id, "it stands").await?);

    withdraw_examples(&world.persist, &[world.examples[0].key()]).await?;
    assert!(!stands(&world.persist, model.artifact_id).await?);
    let reloaded = world.reload().await?;
    assert_eq!((reloaded.in_force, reloaded.changed), (0, true));
    assert_eq!(served(POINT, VARIANT, AXIS), None);
    assert!(put_in_force_by_hand(&world.persist, &asked(), None, "out").await?);
    assert!(!put_in_force_by_hand(&world.persist, &asked(), id, "back").await?);
    assert!(in_force(&world.persist, &asked()).await?.is_none());

    upsert_examples(&world.persist, &world.examples[..1]).await?;
    assert!(
        !stands(&world.persist, model.artifact_id).await?,
        "a new revision is another example"
    );
    world.close().await
}

#[tokio::test]
async fn models_that_cannot_be_checked_are_out_until_they_can() -> anyhow::Result<()> {
    let Some(world) = World::with_evidence().await? else {
        return Ok(());
    };
    let (step, reason) = world.learn().await?;
    assert_eq!(step, Step::Activated, "{reason}");
    world.reload().await?;
    assert!(served(POINT, VARIANT, AXIS).is_some());

    let away = world.db.persist().await?;
    away.pool().close().await;
    assert!(reload(&away).await.is_err());
    assert_eq!(served(POINT, VARIANT, AXIS), None);

    assert_eq!(world.reload().await?.in_force, 1);
    assert!(served(POINT, VARIANT, AXIS).is_some());
    world.close().await
}

#[tokio::test]
async fn an_answer_of_another_model_is_not_todays_answer() -> anyhow::Result<()> {
    let Some(world) = World::before_timings().await? else {
        return Ok(());
    };
    let today = todays(&asked(), &world.overlay);
    let answered = async || {
        let rows = evidence(&world.persist, &asked(), &today, false).await?;
        let by_today = rows.iter().filter(|row| row.incumbent.is_some());
        anyhow::Ok(by_today.map(|row| row.answerer.clone()).collect::<Vec<_>>())
    };
    let before = answered().await?;
    assert_eq!(before.len(), 600);
    assert!(before.iter().all(|by| by.as_ref() == Some(&today.model)));

    sqlx::query(
        "UPDATE decisions.attempts a SET answerer_revision = CASE
                WHEN n.nth <= 200 THEN $1 || '+afit'
                WHEN n.nth <= 400 THEN $1 || 'x' ELSE 'typesafe/jev-1.14+not_recorded' END
           FROM (SELECT id, row_number() OVER (ORDER BY asked_at, id) AS nth FROM decisions.attempts
                  WHERE opportunity_id IN (SELECT opportunity_id FROM decisions.items
                                            WHERE item_key <> 'used:live')) n
          WHERE n.id = a.id",
    )
    .bind(&today.model)
    .execute(world.persist.pool())
    .await?;

    let matched = answered().await?.len();
    assert_eq!(matched, 200, "only today's model, with or without a fit");
    sqlx::query("UPDATE decisions.attempts SET answerer_revision = 'typesafe/jev-1.14+x'")
        .execute(world.persist.pool())
        .await?;
    let (step, reason) = world.learn().await?;
    assert_eq!(step, Step::Kept);
    assert!(reason.contains("only 0 of the 30 groups"), "{reason}");
    let mut revised = world.examples[0].clone();
    revised.features["noise"] = json!(0.25);
    let synced = upsert_examples(&world.persist, &[revised]).await?;
    assert_eq!(synced.revised, 1);
    assert_eq!(world.learn().await?.0, Step::Kept);
    assert_eq!(world.learn().await?.0, Step::Unchanged);
    assert_eq!(world.runs().await?, 2);
    assert!(is_used_live(&world.persist, &asked()).await?);
    let pool = world.persist.pool();
    sqlx::query("UPDATE decisions.attempts SET outcome = 'timeout'")
        .execute(pool)
        .await?;
    assert!(!is_used_live(&world.persist, &asked()).await?);
    sqlx::query("UPDATE decisions.attempts SET outcome = 'answered'")
        .execute(pool)
        .await?;
    for (by, counts) in [
        ("fallback", false),
        ("operator", true),
        ("review_label", true),
    ] {
        sqlx::query("UPDATE decisions.effects SET overridden_by = $1")
            .bind(by)
            .execute(pool)
            .await?;
        let used = is_used_live(&world.persist, &asked()).await?;
        assert_eq!(used, counts, "{by}");
    }
    sqlx::query("UPDATE decisions.effects SET status = 'intended'")
        .execute(world.persist.pool())
        .await?;
    assert!(!is_used_live(&world.persist, &asked()).await?);
    super::speed::tests::check_rule_revision(&world.persist).await?;
    super::replay_tests::check_rule_incumbents(&world.persist, &world.examples[0]).await?;
    world.close().await
}
