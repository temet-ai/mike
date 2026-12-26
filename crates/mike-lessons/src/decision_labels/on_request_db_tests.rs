use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::json;
use wiremock::MockServer;

use super::claim::Claim;
use super::on_request::{Report, Request, Stopped, Tally, dry_run, run};
use super::second_judge::{self, SecondPass};
use super::second_judge_db_tests::{model_answering, seed_authors};
use crate::llm::OpenRouterClient;
use crate::llm::limiter::CallLimiter;
use crate::store::persistence::PersistHandle;
use crate::store::test_support::{TestDb, TestDbHandle};

const POINT: &str = "change_author";

fn calls_an_hour(most: u32) -> Arc<CallLimiter> {
    let hour = Duration::from_secs(3600);
    Arc::new(CallLimiter::new(1000, hour, most, hour))
}

struct Fixture {
    db: TestDbHandle,
    persist: PersistHandle,
    model: MockServer,
    client: OpenRouterClient,
}

impl Fixture {
    async fn with_calls(count: i64) -> anyhow::Result<Option<Self>> {
        let Some(factory) = TestDb::bootstrap().await? else {
            return Ok(None);
        };
        let db = factory.acquire_isolated().await?;
        let persist = db.persist().await?;
        seed_authors(&persist, count).await?;
        let (model, client) = model_answering(json!({"who": "s1", "writes": true})).await?;
        Ok(Some(Self {
            db,
            persist,
            model,
            client: client.with_limiter(calls_an_hour(1000)),
        }))
    }

    async fn ask(&self, each: usize, from: Option<DateTime<Utc>>) -> anyhow::Result<Report> {
        let request = asking_for(each, from);
        Ok(run(&self.persist, &self.client, &request, &mut |_| {}).await?)
    }

    async fn calls(&self) -> anyhow::Result<Vec<i64>> {
        Ok(
            sqlx::query_scalar("SELECT id FROM decisions.records ORDER BY id")
                .fetch_all(self.persist.pool())
                .await?,
        )
    }

    async fn labelled(&self) -> anyhow::Result<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT record_id FROM decisions.labels
              WHERE label_source = 'second_answer' AND is_right AND not_by_jev AND whole_point
              ORDER BY record_id",
        )
        .fetch_all(self.persist.pool())
        .await?)
    }

    async fn asked(&self) -> anyhow::Result<Vec<Vec<u8>>> {
        let Some(requests) = self.model.received_requests().await else {
            anyhow::bail!("the stub model keeps no requests");
        };
        Ok(requests.into_iter().map(|request| request.body).collect())
    }

    async fn finish(self) -> anyhow::Result<()> {
        self.persist.pool().close().await;
        self.db.cleanup().await
    }
}

fn asking_for(each: usize, from: Option<DateTime<Utc>>) -> Request {
    Request::new(Some(POINT.to_owned()), each, from)
}

fn tally(stored: usize) -> Report {
    Report {
        points: vec![Tally {
            point: POINT,
            stored,
            ..Tally::default()
        }],
        stopped: None,
    }
}

#[tokio::test]
async fn dry_run_says_how_many_calls_it_would_ask_about_and_writes_nothing() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_calls(5).await? else {
        return Ok(());
    };
    for (each, to_ask) in [(3, 3), (9, 5)] {
        let report = dry_run(&f.persist, &asking_for(each, None)).await?;
        let expected = Tally {
            point: POINT,
            to_ask,
            ..Tally::default()
        };
        assert_eq!(report.points, [expected]);
    }
    let every_point = dry_run(&f.persist, &Request::new(None, 1, None)).await?;
    let points: Vec<&str> = every_point.points.iter().map(|tally| tally.point).collect();
    assert_eq!(points, second_judge::points().collect::<Vec<_>>());
    let written: i64 = sqlx::query_scalar("SELECT count(*) FROM decisions.outcomes")
        .fetch_one(f.persist.pool())
        .await?;
    assert_eq!((written, f.asked().await?.len()), (0, 0));
    f.finish().await
}

#[tokio::test]
async fn execute_stores_the_asked_number_and_asks_about_no_call_twice() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_calls(9).await? else {
        return Ok(());
    };
    assert_eq!(f.ask(6, None).await?, tally(6));
    assert_eq!((f.labelled().await?.len(), f.asked().await?.len()), (6, 6));
    assert_eq!(f.ask(6, None).await?, tally(3), "three calls are left");
    assert_eq!(f.labelled().await?, f.calls().await?);
    let mut asked = f.asked().await?;
    asked.sort();
    asked.dedup();
    assert_eq!(asked.len(), 9);
    f.finish().await
}

#[tokio::test]
async fn a_call_that_already_has_a_second_answer_is_left_out() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_calls(3).await? else {
        return Ok(());
    };
    let calls = f.calls().await?;
    sqlx::query(
        "INSERT INTO decisions.outcomes (record_id, label, label_source)
         VALUES ($1, 'wrong', 'second_answer'), ($2, 'wrong', 'claude_review')",
    )
    .bind(calls[0])
    .bind(calls[1])
    .execute(f.persist.pool())
    .await?;
    assert_eq!(f.ask(5, None).await?, tally(2));
    assert_eq!(f.labelled().await?, calls[1..]);
    f.finish().await
}

#[tokio::test]
async fn a_call_outside_the_window_is_left_out() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_calls(3).await? else {
        return Ok(());
    };
    let calls = f.calls().await?;
    sqlx::query(
        "UPDATE decisions.records r SET created_at = now() - make_interval(hours => aged.hours)
           FROM (VALUES ($1::bigint, 30), ($2::bigint, 90)) AS aged(id, hours) WHERE aged.id = r.id",
    )
    .bind(calls[1])
    .bind(calls[2])
    .execute(f.persist.pool())
    .await?;
    assert_eq!(
        f.ask(5, None).await?,
        tally(1),
        "the worker's last 24 hours"
    );
    assert_eq!(f.labelled().await?, calls[..1]);
    let two_days_ago = Utc::now() - chrono::Duration::hours(48);
    assert_eq!(f.ask(5, Some(two_days_ago)).await?, tally(1));
    assert_eq!(f.labelled().await?, calls[..2]);
    f.finish().await
}

#[tokio::test]
async fn the_worker_still_has_its_daily_limit_after_the_command_ran() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_calls(8).await? else {
        return Ok(());
    };
    assert_eq!(f.ask(3, None).await?, tally(3));
    let mut hourly = Vec::new();
    for _ in 0..3 {
        let pass = second_judge::run(&f.persist, &f.client, 2).await?;
        hourly.push(pass.labelled);
    }
    assert_eq!(hourly, [1, 1, 0]);
    assert_eq!(f.labelled().await?.len(), 5);
    f.finish().await
}

#[tokio::test]
async fn a_call_somebody_else_is_asking_about_is_not_asked_a_second_time() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_calls(2).await? else {
        return Ok(());
    };
    let calls = f.calls().await?;
    let elsewhere = Claim::take(&f.persist, &calls).await?;
    assert_eq!(f.ask(2, None).await?, tally(0));
    let worker = second_judge::run(&f.persist, &f.client, 5).await?;
    assert_eq!(worker, SecondPass::default());
    assert!(f.asked().await?.is_empty());
    elsewhere.release().await;
    assert_eq!(f.ask(1, None).await?, tally(1));
    let labelled = f.labelled().await?;
    let late = Claim::take(&f.persist, &calls).await?;
    let free: Vec<i64> = calls.into_iter().filter(|call| late.holds(*call)).collect();
    assert_eq!(free.len(), 1);
    assert_ne!(free, labelled, "an answered call cannot be claimed");
    late.release().await;
    f.finish().await
}

#[tokio::test]
async fn the_first_refusal_stops_it_and_keeps_what_was_stored() -> anyhow::Result<()> {
    let Some(mut f) = Fixture::with_calls(20).await? else {
        return Ok(());
    };
    f.client = f.client.with_limiter(calls_an_hour(10));
    let report = f.ask(20, None).await?;
    assert!(
        matches!(report.stopped, Some(Stopped::Refused(_))),
        "{report:?}"
    );
    let stored = report.points[0].stored;
    assert!((1..10).contains(&stored), "{report:?}");
    assert_eq!(report.points, tally(stored).points);
    let (labelled, asked) = (f.labelled().await?.len(), f.asked().await?.len());
    assert_eq!((labelled, asked), (stored, stored));
    f.finish().await
}

#[tokio::test]
async fn a_call_mike_left_undecided_is_counted_and_another_takes_its_place() -> anyhow::Result<()> {
    let Some(mut f) = Fixture::with_calls(0).await? else {
        return Ok(());
    };
    sqlx::query(
        "INSERT INTO decisions.records
             (point, mode, question_set, question_set_hash, model_requested, state, questions,
              request_body, outcome, answers, thresholds, applied)
         SELECT 'correction_classifier', 'on', 'test_v1', 'h', 'typesafe/jev-1.14', '{}',
                '{\"corrects_prior_turn\": {\"type\": \"noul\", \"instructions\": \"\",
                                            \"criteria\": {\"true\": \"\", \"false\": \"\"}}}',
                '{}', 'ok',
                jsonb_build_object('corrects_prior_turn',
                                   jsonb_build_object('type', 'noul', 'noul', p)),
                '{\"correction_at\": 0.7, \"clarification_at\": 0.3}', 'none'
           FROM unnest(ARRAY[0.9, 0.5, 0.5, 0.8]) AS p",
    )
    .execute(f.persist.pool())
    .await?;
    let (model, client) = model_answering(json!({"corrects_prior_turn": true})).await?;
    (f.model, f.client) = (model, client);
    let request = Request::new(Some("correction_classifier".to_owned()), 3, None);
    let mut shown = Vec::new();
    let report = run(&f.persist, &f.client, &request, &mut |tally| {
        shown.push(tally.stored)
    })
    .await?;
    let [tally] = report.points.as_slice() else {
        anyhow::bail!("{report:?}");
    };
    assert_eq!((tally.stored, tally.undecided, tally.failed), (2, 2, 0));
    assert_eq!((shown.last(), f.asked().await?.len()), (Some(&2), 2));
    f.finish().await
}
