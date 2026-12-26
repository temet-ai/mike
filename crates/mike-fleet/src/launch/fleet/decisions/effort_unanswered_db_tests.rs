use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{Duration, Utc};
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use super::super::config::Mode;
use super::super::effort_queue::{self, MAX_TRIES, Queue};
use super::super::test_support::DecisionsFixture;
use super::db_tests::decisions;
use super::pass::LAST_PASS;
use super::*;
use crate::llm::decisions::{trace, typed_stub};
use crate::store::persistence::fleet::tests::seed::{seed_request, seed_response, usage};
use crate::store::persistence::launch_repo::LaunchPersist as _;

const STEPS: usize = 10;

#[derive(Clone, Copy)]
enum Fails {
    TheOldest,
    Every,
}

struct Steps {
    fx: DecisionsFixture,
    jev: MockServer,
    oldest: i64,
    healed: Arc<AtomicBool>,
}

fn steps_of(body: &Value) -> Vec<i64> {
    body["state"]["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|step| step["step"].as_i64())
        .collect()
}

fn all_work(steps: &[i64]) -> Value {
    let answers: serde_json::Map<String, Value> = steps
        .iter()
        .map(|id| {
            (
                format!("step_{id}"),
                json!({"type": "choice", "choice": "work",
                       "probabilities": {"work": 0.9, "machinery": 0.05, "waiting": 0.05}}),
            )
        })
        .collect();
    json!({
        "model": "small-1",
        "answers": answers,
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    })
}

async fn failing(
    bad: Option<i64>,
    failure: ResponseTemplate,
    healed: Arc<AtomicBool>,
) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
        .respond_with(move |request: &Request| {
            let asked = steps_of(&request.body_json().unwrap_or_default());
            let fails = bad.is_none_or(|bad| asked.contains(&bad));
            if fails && !healed.load(Ordering::SeqCst) {
                return failure.clone();
            }
            ResponseTemplate::new(200).set_body_json(all_work(&asked))
        })
        .mount(&server)
        .await;
    server
}

impl Steps {
    async fn seeded(fails: Fails, failure: ResponseTemplate) -> anyhow::Result<Option<Self>> {
        match DecisionsFixture::boot(json!({})).await? {
            Some(fx) => Self::added_to(fx, fails, failure).await.map(Some),
            None => Ok(None),
        }
    }

    async fn added_to(
        fx: DecisionsFixture,
        fails: Fails,
        failure: ResponseTemplate,
    ) -> anyhow::Result<Self> {
        let Some((session, project)) = fx.handle.launch().resolve_session_core(fx.worker).await?
        else {
            anyhow::bail!("the worker session was not seeded");
        };
        let mut ids = Vec::new();
        for at in 0..STEPS {
            let sent = Utc::now() + Duration::seconds(2 + i64::try_from(at)?);
            let id = seed_request(fx.handle.pool(), session, project, None, sent).await?;
            seed_response(fx.handle.pool(), id, &usage(100, 0, 0)).await?;
            ids.push(id);
        }
        sqlx::query(
            "UPDATE requests.requests SET human_prompt = 'please start', author_kind_id = 1
              WHERE id = ANY($1)",
        )
        .bind(&ids)
        .execute(fx.handle.pool())
        .await?;
        anyhow::ensure!(observe(&fx.handle, &fx.run).await == STEPS as u64);
        let oldest = ids[0];
        let bad = match fails {
            Fails::TheOldest => Some(oldest),
            Fails::Every => None,
        };
        let healed = Arc::new(AtomicBool::new(false));
        let jev = failing(bad, failure, healed.clone()).await;
        Ok(Self {
            fx,
            jev,
            oldest,
            healed,
        })
    }

    fn heal(&self) {
        self.healed.store(true, Ordering::SeqCst);
    }

    async fn calls_with_the_oldest(&self) -> usize {
        self.jev
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|call| steps_of(&call.body_json().unwrap_or_default()).contains(&self.oldest))
            .count()
    }

    async fn until_the_oldest_is_asked(&self) {
        while self.calls_with_the_oldest().await == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    async fn fleet_ends(&self) -> anyhow::Result<usize> {
        let layer = decisions(&self.jev, &self.fx)?;
        let run = (self.fx.run.as_str(), self.fx.fleet_id);
        Ok(label_rest(Some(&layer), Mode::On, &self.fx.handle, run).await)
    }

    async fn ticks(&self, count: usize) -> anyhow::Result<()> {
        let layer = decisions(&self.jev, &self.fx)?;
        for _ in 0..count {
            effort_queue::with(&self.fx.run, Queue::make_due);
            let run = (self.fx.run.as_str(), self.fx.fleet_id);
            label_pass(Some(&layer), Mode::On, &self.fx.handle, run).await;
        }
        Ok(())
    }

    async fn unlabelled(&self) -> anyhow::Result<Vec<i64>> {
        let left = self
            .fx
            .handle
            .fleet()
            .unlabelled_efforts(&self.fx.run, 100)
            .await?;
        Ok(left.iter().map(|step| step.request_id).collect())
    }
}

fn failures() -> [ResponseTemplate; 2] {
    [
        ResponseTemplate::new(200).set_body_json(json!("not an answer")),
        ResponseTemplate::new(500),
    ]
}

#[tokio::test]
async fn label_pass_a_step_that_always_fails_holds_up_no_other_and_is_labelled_at_the_end()
-> anyhow::Result<()> {
    let Some(mut fx) = DecisionsFixture::boot(json!({})).await? else {
        return Ok(());
    };
    for failure in failures() {
        let steps = Steps::added_to(fx, Fails::TheOldest, failure).await?;
        steps.ticks(2 * STEPS).await?;
        assert_eq!(steps.unlabelled().await?, [steps.oldest]);
        assert_eq!(steps.calls_with_the_oldest().await, MAX_TRIES as usize);

        steps.heal();
        assert_eq!(steps.fleet_ends().await?, 1);
        assert!(steps.unlabelled().await?.is_empty());
        effort_queue::forget(&steps.fx.run);
        fx = steps.fx;
    }
    fx.finish().await
}

#[tokio::test]
async fn label_pass_after_an_outage_labels_every_step() -> anyhow::Result<()> {
    let Some(steps) = Steps::seeded(Fails::Every, ResponseTemplate::new(500)).await? else {
        return Ok(());
    };
    steps.ticks(3).await?;
    assert_eq!(steps.unlabelled().await?.len(), STEPS);
    steps.heal();
    steps.ticks(STEPS + 1).await?;
    assert!(steps.unlabelled().await?.is_empty());
    steps.fx.finish().await
}

#[tokio::test]
async fn label_rest_stops_at_the_first_call_nobody_answers() -> anyhow::Result<()> {
    let Some(steps) = Steps::seeded(Fails::Every, ResponseTemplate::new(500)).await? else {
        return Ok(());
    };
    assert_eq!(steps.fleet_ends().await?, 0);
    assert_eq!(steps.calls_with_the_oldest().await, 1);
    steps.fx.finish().await
}

#[tokio::test]
async fn label_rest_ends_on_time_though_a_call_is_not_answered() -> anyhow::Result<()> {
    use std::time::Duration;
    const ANSWERED_WITHIN: Duration = Duration::from_secs(30);
    let slow = ResponseTemplate::new(500).set_delay(Duration::from_secs(60));
    let Some(steps) = Steps::seeded(Fails::Every, slow).await? else {
        return Ok(());
    };
    let layer = decisions(&steps.jev, &steps.fx)?;
    layer
        .in_force
        .update_settings(|settings| typed_stub::answer_within(settings, ANSWERED_WITHIN));
    let run = (steps.fx.run.as_str(), steps.fx.fleet_id);
    let started = tokio::time::Instant::now();
    let time_passes = async {
        tokio::time::timeout(ANSWERED_WITHIN, steps.until_the_oldest_is_asked()).await?;
        trace::settled(&steps.fx.handle).await;
        tokio::time::pause();
        tokio::time::advance(LAST_PASS).await;
        tokio::time::resume();
        anyhow::Ok(())
    };
    let pass = label_rest(Some(&layer), Mode::On, &steps.fx.handle, run);
    let (labelled, passed) = tokio::join!(pass, time_passes);
    passed?;
    assert_eq!(labelled, 0);
    assert!(started.elapsed() < ANSWERED_WITHIN);
    assert_eq!(steps.calls_with_the_oldest().await, 1);
    assert_eq!(steps.unlabelled().await?.len(), STEPS);
    steps.fx.finish().await
}
