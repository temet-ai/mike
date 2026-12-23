use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};

use super::super::{Pass, Tick, run_now};
use super::refresh;
use crate::config::ProxyConfig;
use crate::lesson_use::bands::Bands;
use crate::state::AppState;
use crate::store::persistence::lessons::situation_test_fixture::SituationFixture;

async fn judged_history(f: &SituationFixture, supplies: i32) -> anyhow::Result<()> {
    let lesson = f.lesson("a lesson with a history").await?;
    sqlx::query(
        "WITH item AS (
             INSERT INTO memory.supplied_items
                    (session_id, request_id, item_kind, lesson_id, route, item_text, score, fan,
                     supplied_at)
             SELECT s.id, $2, 'lesson', $3, 'proxy', 'a lesson', 0.05 + 0.009 * (n * 31 % 97), 3,
                    now() - n * interval '1 hour'
               FROM sessions.sessions s, generate_series(1, $4) n
              WHERE s.session_uuid = $1
             RETURNING id, score)
         INSERT INTO memory.supplied_item_verdicts
                (supplied_item_id, verdict, rationale, model, input_text, question_set)
         SELECT id, CASE WHEN (id * 7919 + 13) % 1009 < 1009 * (0.05 + 0.6 * score)
                         THEN 'used' ELSE 'not_applicable' END,
                'test', 'test', '', 'v1'
           FROM item",
    )
    .bind(f.session)
    .bind(f.requests[0])
    .bind(lesson)
    .bind(supplies)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn state_with_a_key() -> anyhow::Result<AppState> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let mut toggles = (*state.in_force.toggles()).clone();
    toggles.judge_lessons = true;
    state.in_force.set_toggles(toggles);
    state
        .steerer_openrouter_key
        .store(Arc::new(Some(secrecy::SecretString::new("sk-test".into()))));
    Ok(state)
}

async fn after(f: &SituationFixture, mut tick: Tick, now: DateTime<Utc>) -> anyhow::Result<i64> {
    refresh(&f.handle, &mut tick, now).await;
    if let Tick::Ran(pass) = &tick {
        anyhow::ensure!(!pass.database_failed, "the fit failed: {:?}", pass.error);
    }
    fits(f).await
}

async fn fits(f: &SituationFixture) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM memory.lesson_use_calibrations")
            .fetch_one(f.handle.pool())
            .await?,
    )
}

#[tokio::test]
async fn lesson_use_fit_writes_row_with_rising_bands() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let (ran, now) = (Tick::Ran(Pass::default()), Utc::now());
    assert_eq!(
        after(&f, ran.clone(), now).await?,
        0,
        "nothing is judged yet"
    );

    judged_history(&f, 1000).await?;
    assert_eq!(after(&f, Tick::NoClient, now).await?, 0);
    let state = state_with_a_key().await?;
    let pass = run_now(&state, &f.handle, now).await;
    assert!(matches!(pass, Tick::Ran(_)), "{pass:?}");
    assert_eq!(fits(&f).await?, 1, "the pass itself makes the fit");
    assert_eq!(after(&f, ran.clone(), now).await?, 1);
    let (adopted, bands, train, held_out): (bool, sqlx::types::Json<Bands>, i32, i32) =
        sqlx::query_as(
            "SELECT adopted, bands, train_rows, held_out_rows
               FROM memory.lesson_use_calibrations",
        )
        .fetch_one(f.handle.pool())
        .await?;
    assert!(adopted);
    assert_eq!((train, held_out), (800, 200));
    let used: Vec<usize> = bands.probability.iter().map(|band| band.used).collect();
    assert_eq!(used.len(), 5);
    assert!(
        used.last() >= used.first().map(|low| low * 2).as_ref(),
        "{used:?}"
    );
    assert!(bands.probability_not_jev.is_empty());

    assert_eq!(after(&f, ran.clone(), now + Duration::hours(23)).await?, 1);
    assert_eq!(after(&f, ran, now + Duration::hours(25)).await?, 2);
    f.db.cleanup().await
}
