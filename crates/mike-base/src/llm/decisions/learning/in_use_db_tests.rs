use chrono::{Duration, Utc};
use serde_json::json;

use super::cycle::Step;
use super::cycle_db_tests::{World, asked};
use super::run_store::{applied, in_force, stands};
use super::{NewExample, upsert_examples, withdraw_examples};

const ITEMS: usize = 40;

struct InUse {
    world: World,
    model: i64,
    wrong_with_yes: Vec<NewExample>,
}

impl InUse {
    async fn new() -> anyhow::Result<Option<Self>> {
        let Some(world) = World::with_evidence().await? else {
            return Ok(None);
        };
        let (step, reason) = world.learn().await?;
        anyhow::ensure!(step == Step::Activated, "{reason}");
        let model = in_force(&world.persist, &asked()).await?;
        let model = model.ok_or_else(|| anyhow::anyhow!("nothing in force"))?;
        let soon = Utc::now() + Duration::hours(1);
        let wrong_with_yes: Vec<NewExample> = (0..ITEMS)
            .map(|n| NewExample {
                item_key: format!("later:{n}"),
                source_key: format!("later:{n}"),
                group_key: format!("group:later:{n}"),
                decided_at: soon + Duration::minutes(n as i64),
                available_at: soon + Duration::minutes(n as i64),
                features: json!({"signal": 0.99, "noise": 0.5, "always": 1.0}),
                target: "false".to_owned(),
                ..world.examples[n].clone()
            })
            .collect();
        upsert_examples(&world.persist, &wrong_with_yes).await?;
        Ok(Some(Self {
            world,
            model: model.artifact_id,
            wrong_with_yes,
        }))
    }

    async fn used(&self, as_given: (&str, Option<bool>, Option<&str>)) -> anyhow::Result<()> {
        self.world
            .use_answer(self.model, &self.wrong_with_yes, as_given)
            .await
    }

    async fn counted(&self) -> anyhow::Result<usize> {
        let uses = applied(&self.world.persist, &asked(), self.model, false).await?;
        Ok(uses.len())
    }

    async fn next_step(&self) -> anyhow::Result<(Step, String)> {
        self.world.learn_on(false).await
    }
}

#[tokio::test]
async fn a_harmful_use_counts_although_a_later_one_was_right() -> anyhow::Result<()> {
    let Some(it) = InUse::new().await? else {
        return Ok(());
    };
    it.used(("true", None, None)).await?;
    it.used(("false", None, None)).await?;
    assert_eq!(it.counted().await?, 2 * ITEMS);

    let (step, reason) = it.next_step().await?;

    assert_eq!(step, Step::TakenBack, "{reason}");
    assert!(reason.contains("in use its mistakes cost"), "{reason}");
    it.world.close().await
}

#[tokio::test]
async fn an_answer_the_caller_did_not_act_on_is_no_harm() -> anyhow::Result<()> {
    let Some(it) = InUse::new().await? else {
        return Ok(());
    };
    it.used(("true", None, Some("held_back"))).await?;
    it.used(("true", Some(false), None)).await?;
    assert_eq!(it.counted().await?, 0);
    assert_eq!(it.next_step().await?.0, Step::Waiting);

    it.used(("true", Some(true), Some("operator"))).await?;
    assert_eq!(
        it.counted().await?,
        ITEMS,
        "a person put it right afterwards"
    );
    withdraw_examples(&it.world.persist, &keys(&it.wrong_with_yes)).await?;
    let (step, reason) = it.next_step().await?;
    assert_eq!(
        step,
        Step::Waiting,
        "what proved the harm is gone: {reason}"
    );

    upsert_examples(&it.world.persist, &it.wrong_with_yes).await?;
    assert_eq!(it.next_step().await?.0, Step::TakenBack);
    it.world.close().await
}

fn keys(examples: &[NewExample]) -> Vec<super::ExampleKey> {
    examples.iter().map(NewExample::key).collect()
}

#[tokio::test]
async fn a_model_stays_in_use_until_the_fit_on_corrected_answers_replaces_it() -> anyhow::Result<()>
{
    let Some(it) = InUse::new().await? else {
        return Ok(());
    };
    withdraw_examples(&it.world.persist, &keys(&it.wrong_with_yes)).await?;
    let learned: String = sqlx::query_scalar(
        "SELECT e.item_key FROM decisions.learning_runs r
           JOIN decisions.learning_examples e ON e.id = r.train_ids[1]
          WHERE r.artifact_id = $1 ORDER BY r.id LIMIT 1",
    )
    .bind(it.model)
    .fetch_one(it.world.persist.pool())
    .await?;
    let was = it.world.examples.iter().find(|one| one.item_key == learned);
    let mut corrected = was
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("no {learned}"))?;
    corrected.target = (corrected.target != "true").to_string();
    upsert_examples(&it.world.persist, &[corrected]).await?;

    assert!(stands(&it.world.persist, it.model).await?);
    let (step, reason) = it.world.learn().await?;
    let after = in_force(&it.world.persist, &asked()).await?;
    let after = after.ok_or_else(|| anyhow::anyhow!("nothing in use: {reason}"))?;
    match step {
        Step::Activated => assert_ne!(after.artifact_id, it.model),
        Step::Kept => assert_eq!(after.artifact_id, it.model),
        other => anyhow::bail!("{other:?}: {reason}"),
    }
    it.world.close().await
}
