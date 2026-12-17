use super::super::left_out::settle;
use super::recovery::run_on;
use super::*;
use crate::session_state::SessionKind;
use crate::session_state::actors::PEOPLE;

const JUDGES: [Actor; 2] = [Actor::Turn, Actor::Session];
const WHOLE: u32 = 500;

async fn age_inputs(fx: &Fixture, sid: i64) -> anyhow::Result<()> {
    let aged = "UPDATE state.session_work SET input_changed_at=now()-interval '2 minutes'
                 WHERE session_id=$1";
    run_on(&fx.persist, sid, aged).await
}

async fn quiet_session(fx: &Fixture) -> anyhow::Result<(i64, Uuid)> {
    let (sid, uuid) = fx.session("interactive").await?;
    let quiet = "UPDATE sessions.sessions SET first_seen=now()-interval '26 hours',
                        last_seen=now()-interval '25 hours' WHERE id=$1";
    run_on(&fx.persist, sid, quiet).await?;
    age_inputs(fx, sid).await?;
    Ok((sid, uuid))
}

#[derive(Debug, PartialEq, sqlx::FromRow)]
struct Work {
    status: String,
    last_result: String,
    open_inputs: i64,
}

fn work(status: &str, last_result: &str, open_inputs: i64) -> Option<Work> {
    Some(Work {
        status: status.to_owned(),
        last_result: last_result.to_owned(),
        open_inputs,
    })
}

async fn work_of(db: &PersistHandle, sid: i64, actor: Actor) -> anyhow::Result<Option<Work>> {
    Ok(sqlx::query_as(
        "SELECT w.status,w.last_result,count(i.id) AS open_inputs
           FROM state.session_work w
           LEFT JOIN state.session_inputs i ON i.work_id=w.id AND i.completed_at IS NULL
          WHERE w.session_id=$1 AND w.actor_kind=$2 GROUP BY w.id",
    )
    .bind(sid)
    .bind(actor.name())
    .fetch_optional(db.pool())
    .await?)
}

async fn set_kind(db: &PersistHandle, sid: i64, kind: SessionKind) -> anyhow::Result<()> {
    sqlx::query("UPDATE sessions.sessions SET kind=$2 WHERE id=$1")
        .bind(sid)
        .bind(kind.as_str())
        .execute(db.pool())
        .await?;
    Ok(())
}

async fn claim(fx: &Fixture, sid: i64, actor: Actor) -> anyhow::Result<Option<Input>> {
    let only = Selection {
        only_session: Some(sid),
        ..Selection::default()
    };
    Ok(fx
        .persist
        .eval()
        .claim_input(actor.name(), fx.executor, only)
        .await?)
}

#[tokio::test]
async fn a_quiet_session_comes_back_with_its_next_turn() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let db = &fx.persist;
    let (quiet, uuid) = quiet_session(&fx).await?;
    let (just_changed, _) = quiet_session(&fx).await?;
    let changed = "UPDATE state.session_work SET input_changed_at=now()-interval '50 seconds'
                    WHERE session_id=$1";
    run_on(db, just_changed, changed).await?;
    let (running, _) = quiet_session(&fx).await?;
    let run = "UPDATE state.session_work SET status='running',
                      claim_expires_at=now()+interval '5 minutes' WHERE session_id=$1";
    run_on(db, running, run).await?;
    let (active, _) = fx.session("interactive").await?;
    age_inputs(&fx, active).await?;

    assert_eq!(settle(db, Actor::Turn, WHOLE).await?, 1);
    let settled = work_of(db, quiet, Actor::Turn).await?;
    assert_eq!(settled, work("waiting", "session_quiet", 1));
    assert!(claim(&fx, quiet, Actor::Turn).await?.is_none());
    for (sid, status) in [
        (just_changed, "pending"),
        (running, "running"),
        (active, "pending"),
    ] {
        let left_alone = work_of(db, sid, Actor::Turn).await?;
        assert_eq!(left_alone, work(status, "", 1));
    }

    let seen = "UPDATE sessions.sessions SET last_seen=now() WHERE id=$1";
    run_on(db, quiet, seen).await?;
    seed_session_turns(db.pool(), &uuid.to_string(), fx.project, 1).await?;
    let back = work_of(db, quiet, Actor::Turn).await?;
    assert_eq!(back, work("pending", "session_quiet", 2));
    let turns: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM memory.operator_turns WHERE session_id=$1 ORDER BY id")
            .bind(quiet)
            .fetch_all(db.pool())
            .await?;
    assert_eq!(turns.len(), 2);
    for turn in turns {
        let job = claim(&fx, quiet, Actor::Turn)
            .await?
            .ok_or_else(|| anyhow::anyhow!("turn {turn} was not claimed"))?;
        assert_eq!(job.claim.input_turn_id, Some(turn));
        assert!(job.finish(db, Completion::Empty).await?);
    }
    fx.db.cleanup().await
}

#[tokio::test]
async fn the_queue_takes_the_kinds_the_claim_takes() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let db = &fx.persist;
    let mut left_out = Vec::new();
    for kind in SessionKind::ALL {
        let (before, _) = fx.session("unknown").await?;
        age_inputs(&fx, before).await?;
        set_kind(db, before, kind).await?;
        let (after, _) = fx.session(kind.as_str()).await?;
        for judge in JUDGES {
            let named = format!("{} of {}", judge.name(), kind.as_str());
            let claimed = claim(&fx, before, judge).await?.is_some();
            let queued = work_of(db, after, judge).await?.is_some();
            assert_eq!(queued, claimed, "{named}");
            assert_eq!(claimed, PEOPLE.contains(&kind), "{named}");
        }
        if !PEOPLE.contains(&kind) {
            left_out.push(before);
        }
    }
    for judge in JUDGES {
        let settled = settle(db, judge, WHOLE).await?;
        assert_eq!(settled, left_out.len() as u64, "{}", judge.name());
        for sid in &left_out {
            let found = work_of(db, *sid, judge).await?;
            assert_eq!(found, work("waiting", "session_kind", 1));
        }
    }
    fx.db.cleanup().await
}

#[tokio::test]
async fn settling_goes_on_until_nothing_is_left() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let db = &fx.persist;
    let mut sessions = Vec::new();
    for _ in 0..5 {
        sessions.push(quiet_session(&fx).await?.0);
    }
    assert_eq!(settle(db, Actor::Turn, 2).await?, 5);
    for sid in sessions {
        let settled = work_of(db, sid, Actor::Turn).await?;
        assert_eq!(settled, work("waiting", "session_quiet", 1));
    }
    assert_eq!(settle(db, Actor::Turn, 2).await?, 0);
    fx.db.cleanup().await
}

#[tokio::test]
async fn a_judge_that_is_switched_off_still_settles_its_work() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let db = fx.persist.clone().as_machine(fx.executor.machine);
    crate::mike_state::set_current_boot(fx.executor.boot_id);
    let (sid, _) = quiet_session(&fx).await?;
    let mut state = AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(db.clone());
    let mut toggles = (*state.in_force.toggles()).clone();
    toggles.session_judge = false;
    state.in_force.set_toggles(toggles);

    spawn(&state, Actor::Session, |_, _| async {
        Ok(Completion::Empty)
    });
    let refused = || crate::worker_state::find(SESSION.name).and_then(|record| record.last_skip());
    tokio::time::timeout(Duration::from_secs(10), async {
        while refused().is_none() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await?;
    assert_eq!(refused().as_deref(), Some(Skip::ToggleOff.as_str()));
    let settled = work_of(&db, sid, Actor::Session).await?;
    assert_eq!(settled, work("waiting", "session_quiet", 1));
    state.shutdown().cancel();
    fx.db.cleanup().await
}
