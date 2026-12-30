use chrono::{DateTime, Duration, Utc};

use super::{begin, due, had_its_day, waiting, window};
use crate::judge_worker::jev_turn::jev_turn_tests::{
    NEARLY_A_FAULT, REDIRECTED, answer_with_the_last_turn, jev_server,
};
use crate::judge_worker::live_judge::LiveJudge;
use crate::judge_worker::live_shared::LiveJudgeShared;
use crate::judge_worker::ownership_test_support::{Fixture, breaker};
use crate::judge_worker::rejudge::drain;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::typed_stub;
use crate::settings::SettingsOverlay;
use crate::store::persistence::eval_rejudge::{CATCH_UP, RejudgeRunRow};
use crate::store::persistence::operator_turns::judge_claim::HistoryClaim;

fn run(created_by: &str, status: &str, created_at: DateTime<Utc>) -> RejudgeRunRow {
    RejudgeRunRow {
        id: 1,
        role: "turn_judge".to_owned(),
        bundle_id: 94,
        window_since: created_at,
        window_until: created_at,
        daily_call_cap: 300,
        status: status.to_owned(),
        estimated_calls: 0,
        estimated_usd: None,
        created_by: created_by.to_owned(),
        created_at,
        started_at: None,
        finished_at: None,
    }
}

#[test]
fn due_once_a_day_and_never_beside_another_run() {
    let now = Utc::now();
    let day_old = now - Duration::days(1);
    let newer = day_old + Duration::minutes(1);
    assert!(due(&[], now));
    assert!(due(&[run(CATCH_UP, "done", day_old)], now));
    assert!(!due(&[run(CATCH_UP, "done", newer)], now));
    assert!(!due(&[run(CATCH_UP, "cancelled", newer)], now));
    assert!(due(&[run("operator", "done", newer)], now));
    assert!(!due(&[run("operator", "running", day_old)], now));
    assert!(!due(&[run(CATCH_UP, "queued", day_old)], now));
}

#[test]
fn a_catch_up_ends_after_a_day_so_that_the_next_one_sees_newer_turns() {
    let now = Utc::now();
    let day_old = now - Duration::days(1);
    assert!(had_its_day(&run(CATCH_UP, "running", day_old), now));
    let newer = day_old + Duration::minutes(1);
    assert!(!had_its_day(&run(CATCH_UP, "running", newer), now));
    assert!(!had_its_day(&run("operator", "running", day_old), now));
}

async fn closed_days_ago(f: &Fixture) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE memory.operator_turns
            SET closed_at = now() - interval '3 days' + make_interval(secs => id::int),
                judge_queued_at = NULL
          WHERE id = ANY($1)",
    )
    .bind(&f.turns)
    .execute(f.persist.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn catch_up_takes_lost_verdicts_first_and_no_turn_without_an_answer() -> anyhow::Result<()> {
    let Some(f) = Fixture::new(4).await? else {
        return Ok(());
    };
    let [lost, judged, never, silent] = f.turns[..] else {
        anyhow::bail!("the fixture seeds four turns");
    };
    f.model.release();
    assert_eq!(
        f.judge_turns(&f.persist, &[lost, judged]).await?.promoted,
        2
    );
    closed_days_ago(&f).await?;
    sqlx::query(
        "WITH relinked AS (
             UPDATE memory.turn_facts f
                SET next_state = 'resolved', next_genuine_request_id = n.start_request_id
               FROM memory.operator_turns n
              WHERE f.operator_turn_id = $1 AND n.id = $2)
         UPDATE memory.operator_turns SET final_assistant_text = '' WHERE id = $2",
    )
    .bind(lost)
    .bind(silent)
    .execute(f.persist.pool())
    .await?;
    let window = window(f.bundle.id, Utc::now());
    assert_eq!(waiting(&f.persist, &window).await?, 2);
    let claim = HistoryClaim {
        bundle_id: window.bundle_id,
        since: window.since,
        until: window.until,
        held_back: &[],
        worth_judging: true,
        limit: 10,
    };
    assert_eq!(f.persist.claim_history_turns(claim).await?, [lost, never]);
    f.persist.release_judge_leases(&[lost, never]).await?;
    let held = HistoryClaim {
        held_back: &[lost],
        ..claim
    };
    assert_eq!(f.persist.claim_history_turns(held).await?, [never]);
    f.cleanup().await
}

async fn queue_a_new_turn(f: &Fixture, turn: i64, waits: bool) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE memory.operator_turns
            SET closed_at = now(), judge_queued_at = CASE WHEN $2 THEN now() END WHERE id = $1",
    )
    .bind(turn)
    .bind(waits)
    .execute(f.persist.pool())
    .await?;
    Ok(())
}

async fn proposals_queued(f: &Fixture) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM state.session_inputs i
           JOIN state.session_work w ON w.id = i.work_id
          WHERE w.actor_kind = 'lesson_proposer' AND i.event = 'correction'
            AND i.turn_id = ANY($1)",
    )
    .bind(&f.turns)
    .fetch_one(f.persist.pool())
    .await?)
}

#[tokio::test]
async fn catch_up_waits_for_new_turns_and_asks_only_mikes_own_model() -> anyhow::Result<()> {
    let Some(f) = Fixture::new(4).await? else {
        return Ok(());
    };
    let answered = answer_with_the_last_turn(&f).await?;
    closed_days_ago(&f).await?;
    let server = jev_server(&[(REDIRECTED, 0.55), NEARLY_A_FAULT]).await;
    let overlay = typed_stub::overlay(&server.uri());
    let point = crate::analysis::judge::jev::POINT;
    let shared = LiveJudgeShared::default();
    let without = f.judge(&f.persist, &shared);
    assert_eq!(begin(&without, &overlay, Utc::now()).await?, None);
    let judge = LiveJudge {
        jev: Some(Decider::with_mode(
            &f.persist,
            &overlay,
            point,
            DecisionMode::On,
        )),
        ..f.judge(&f.persist, &shared)
    };
    let new = f.turns[3];
    queue_a_new_turn(&f, new, true).await?;
    assert!(begin(&judge, &overlay, Utc::now()).await?.is_some());
    assert_eq!(begin(&judge, &overlay, Utc::now()).await?, None);

    assert_eq!(drain(&judge, &mut breaker(), true).await, 0);
    queue_a_new_turn(&f, new, false).await?;
    assert_eq!(drain(&judge, &mut breaker(), false).await, 0);
    assert_eq!(drain(&without, &mut breaker(), true).await, 0);
    assert_eq!(f.verdict_count().await?, 0);

    assert_eq!(drain(&judge, &mut breaker(), true).await, answered.len());
    assert_eq!(f.verdict_count().await?, 3);
    assert_eq!(f.model.calls(), 0);
    assert_eq!(proposals_queued(&f).await?, 0);
    f.cleanup().await
}

#[tokio::test]
async fn catch_up_judges_the_task_a_program_gave_a_stage_session() -> anyhow::Result<()> {
    let Some(f) = Fixture::new(4).await? else {
        return Ok(());
    };
    let [launched, ..] = answer_with_the_last_turn(&f).await?;
    closed_days_ago(&f).await?;
    sqlx::query(
        "UPDATE memory.turn_facts SET prompt_kind = 'launcher' WHERE operator_turn_id = $1",
    )
    .bind(launched)
    .execute(f.persist.pool())
    .await?;
    let window = window(f.bundle.id, Utc::now());
    assert_eq!(waiting(&f.persist, &window).await?, 3);
    sqlx::query(
        "UPDATE sessions.sessions s SET kind = 'stage' FROM memory.operator_turns t
          WHERE t.id = $1 AND s.id = t.session_id",
    )
    .bind(launched)
    .execute(f.persist.pool())
    .await?;
    assert_eq!(waiting(&f.persist, &window).await?, 4);
    let server = jev_server(&[(REDIRECTED, 0.55), NEARLY_A_FAULT]).await;
    let overlay = typed_stub::overlay(&server.uri());
    let shared = LiveJudgeShared::default();
    let judge = LiveJudge {
        jev: Some(Decider::with_mode(
            &f.persist,
            &overlay,
            crate::analysis::judge::jev::POINT,
            DecisionMode::On,
        )),
        ..f.judge(&f.persist, &shared)
    };
    assert!(begin(&judge, &overlay, Utc::now()).await?.is_some());
    drain(&judge, &mut breaker(), true).await;
    let is_judged: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM memory.turn_verdicts WHERE operator_turn_id = $1)",
    )
    .bind(launched)
    .fetch_one(f.persist.pool())
    .await?;
    assert!(is_judged);
    f.cleanup().await
}

#[test]
fn the_window_leaves_the_last_day_to_the_live_judge() {
    let now = Utc::now();
    let window = window(7, now);
    assert_eq!(window.until, now - Duration::days(1));
    assert_eq!(window.since, now - Duration::days(45));
    assert_eq!(
        SettingsOverlay::default().turn_judge_rejudge_daily_call_cap,
        300
    );
}
