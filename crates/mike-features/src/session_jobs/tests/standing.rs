use super::*;
use crate::store::persistence::state::workers::WorkerRow;
use crate::worker_state::record::blank_row;

struct Case {
    what: &'static str,
    actor: &'static str,
    kind: &'static str,
    given: Vec<String>,
    standing: &'static str,
    held_by: Option<&'static str>,
}

fn queue(actor: &str, event: &str, source: i64, due: &str) -> String {
    format!(
        "SELECT state.queue_session_input($1, '{actor}', '{event}', {source}, {TURN}, NULL, {due})"
    )
}

const TURN: &str = "(SELECT max(id) FROM memory.operator_turns WHERE session_id = $1)";
const REQUEST: &str =
    "(SELECT max(end_request_id) FROM memory.operator_turns WHERE session_id = $1)";
const LATER: &str = "now() + interval '10 minutes'";
const PAST: &str = "now() - interval '1 minute'";

fn step(instance: &str, rank: i32) -> String {
    format!(
        "SELECT state.queue_session_input($1, 'fleet_steerer', 'response', 1, NULL, {REQUEST},
                                          {PAST}, '{instance}', {rank})"
    )
}

fn refused(result: &str) -> String {
    format!(
        "UPDATE state.session_inputs SET result = '{result}' WHERE work_id IN
            (SELECT id FROM state.session_work WHERE session_id = $1)"
    )
}

fn attempt(window_attempts: i32, failures: i32) -> String {
    format!(
        "INSERT INTO session_judges.attempts
                (session_id, judge_model, rubric_version, last_attempt_at, window_started_at,
                 window_attempts, consecutive_failures)
         VALUES ($1, 'test/judge', 3, now(), now(), {window_attempts}, {failures})"
    )
}

fn case(
    what: &'static str,
    actor: &'static str,
    given: Vec<String>,
    standing: &'static str,
    held_by: Option<&'static str>,
) -> Case {
    Case {
        what,
        actor,
        kind: "interactive",
        given,
        standing,
        held_by,
    }
}

fn set(table: &str, change: &str) -> String {
    let key = if table == "sessions.sessions" {
        "id"
    } else {
        "session_id"
    };
    format!("UPDATE {table} SET {change} WHERE {key} = $1")
}

fn due(actor: &str) -> String {
    queue(actor, "closed", 1, PAST)
}

fn pause() -> String {
    "INSERT INTO state.session_resource_pause (resource, until_at)
                 VALUES ('session/' || $1, now() + interval '1 hour')"
        .to_owned()
}

fn open_turn() -> String {
    format!(
        "INSERT INTO memory.turn_facts
                (operator_turn_id, session_id, builder_version, built_at, max_request_id,
                 prompt_kind, prompt_kind_at_close, next_state, next_state_at_close, text_chars,
                 text_cut_at, aborted, interrupted, close_cause, ended_on, ended_on_version)
         VALUES ({TURN}, $1, 'test', now(), {REQUEST}, 'genuine', 'genuine', 'none_session_settled',
                 'none_session_settled', 1, 1, false, false, 'next_prompt', 'report', 'test')
         ON CONFLICT (operator_turn_id) DO UPDATE SET next_state = EXCLUDED.next_state"
    )
}

fn turn_judge_cases() -> Vec<Case> {
    let quiet = set(
        "sessions.sessions",
        "last_seen = now() - interval '25 hours', first_seen = now() - interval '26 hours'",
    );
    let backoff = set(
        "memory.operator_turns",
        "judge_next_attempt_at = now() + interval '1 hour'",
    );
    vec![
        case("due", "turn_judge", vec![due("turn_judge")], "ready", None),
        Case {
            kind: "print",
            ..case(
                "a print session",
                "turn_judge",
                vec![due("turn_judge")],
                "left_out",
                Some("session_kind"),
            )
        },
        case(
            "a day quiet",
            "turn_judge",
            vec![quiet, due("turn_judge")],
            "left_out",
            Some("session_quiet"),
        ),
        case(
            "due later",
            "turn_judge",
            vec![queue("turn_judge", "closed", 1, LATER)],
            "scheduled",
            Some("due_later"),
        ),
        case(
            "a refused call",
            "turn_judge",
            vec![
                queue("turn_judge", "closed", 1, LATER),
                refused("resource_refused"),
            ],
            "refused",
            Some("resource_refused"),
        ),
        case(
            "asked again later",
            "turn_judge",
            vec![
                queue("turn_judge", "closed", 1, LATER),
                refused("execution_failed"),
            ],
            "waiting",
            Some("execution_failed"),
        ),
        case(
            "the turn backs off",
            "turn_judge",
            vec![backoff, due("turn_judge")],
            "waiting",
            Some("judge_backoff"),
        ),
        case(
            "an open session",
            "turn_judge",
            vec![open_turn(), queue("turn_judge", "facts", 1, PAST)],
            "scheduled",
            Some("session_open"),
        ),
        case(
            "a paused session",
            "turn_judge",
            vec![pause(), due("turn_judge")],
            "refused",
            Some("session_cap"),
        ),
    ]
}

fn session_judge_cases() -> Vec<Case> {
    vec![
        case(
            "effects pass a pause",
            "judge_effect",
            vec![pause(), due("judge_effect")],
            "ready",
            None,
        ),
        case(
            "due",
            "session_judge",
            vec![due("session_judge")],
            "ready",
            None,
        ),
        case(
            "the allowance is spent",
            "session_judge",
            vec![attempt(3, 0), due("session_judge")],
            "refused",
            Some("daily_allowance"),
        ),
        case(
            "the session backs off",
            "session_judge",
            vec![attempt(1, 2), due("session_judge")],
            "waiting",
            Some("judge_backoff"),
        ),
        case(
            "the allowance is left",
            "session_judge",
            vec![attempt(2, 0), due("session_judge")],
            "ready",
            None,
        ),
    ]
}

fn step_cases() -> Vec<Case> {
    let work = |change: &str| set("state.session_work", change);
    let two = |actor: &str| vec![queue(actor, "a", 1, LATER), queue(actor, "b", 2, PAST)];
    vec![
        case("first step", "fleet_steerer", vec![step("first", 0)], "ready", None),
        case("a label passes an earlier one", "turn_guard_label", two("turn_guard_label"), "ready", None),
        case("settling", "turn_guard_label", vec![queue("turn_guard_label", "a", 1, LATER), refused("settling")], "scheduled", Some("settling")),
        case("a proposal waits for an earlier one", "lesson_proposer", two("lesson_proposer"), "scheduled", Some("due_later")),
        case("a lost claim", "lesson_proposer", vec![queue("lesson_proposer", "a", 1, PAST), work("due_at = now() + interval '30 minutes', retry_reason = 'claim_expired_uncertain'")], "waiting", Some("claim_expired_uncertain")),
        case("running", "steering_intake", vec![queue("steering_intake", "a", 1, PAST), work("status = 'running', claim_expires_at = now() + interval '1 minute'")], "running", None),
        case("failed", "steering_intake", vec![queue("steering_intake", "a", 1, PAST), work("status = 'failed', retry_reason = 'gave up'")], "failed", Some("gave up")),
        case("no machine", "steering_delivery", vec![queue("steering_delivery", "a", 1, PAST)], "left_out", Some("no_machine")),
        case("delivery awaited", "steering_delivery", vec![queue("steering_delivery", "a", 1, LATER), refused("awaiting_delivery"), "UPDATE sessions.sessions SET machine_uuid = (SELECT max(machine_uuid::text)::uuid FROM state.boots) WHERE id = $1".to_owned()], "scheduled", Some("awaiting_delivery")),
    ]
}

type Standing = (String, Option<String>, Option<i64>);

async fn standings(db: &PersistHandle, session: i64, actor: &str) -> anyhow::Result<Vec<Standing>> {
    Ok(sqlx::query_as(
        "SELECT standing, held_by, input_id FROM state.session_work_standing
          WHERE session_id = $1 AND actor = $2 ORDER BY work_id",
    )
    .bind(session)
    .bind(actor)
    .fetch_all(db.pool())
    .await?)
}

async fn heartbeat(db: &PersistHandle, machine: Uuid, secs_ago: f64) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE state.boots SET heartbeat_at = now() - make_interval(secs => $2)
          WHERE machine_uuid = $1",
    )
    .bind(machine)
    .bind(secs_ago)
    .execute(db.pool())
    .await?;
    Ok(())
}

async fn run_on(db: &PersistHandle, session: i64, statement: &str) -> anyhow::Result<()> {
    sqlx::query(sqlx::AssertSqlSafe(statement.to_owned()))
        .bind(session)
        .execute(db.pool())
        .await
        .map_err(|error| anyhow::anyhow!("{statement}: {error}"))?;
    Ok(())
}

#[tokio::test]
async fn ready_is_what_the_claim_takes() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let db = &fx.persist;
    heartbeat(db, fx.executor.machine, 5.0).await?;
    let cases = [turn_judge_cases(), session_judge_cases(), step_cases()];
    for case in cases.into_iter().flatten() {
        let (session, _) = fx.session(case.kind).await?;
        let clear = "DELETE FROM state.session_work WHERE session_id = $1";
        run_on(db, session, clear).await?;
        for statement in &case.given {
            run_on(db, session, statement).await?;
        }
        let said = standings(db, session, case.actor).await?;
        let named = format!("{}: {} {said:?}", case.actor, case.what);
        let [(standing, held_by, input)] = said.as_slice() else {
            anyhow::bail!("{named}");
        };
        assert_eq!(standing, case.standing, "{named}");
        assert_eq!(held_by.as_deref(), case.held_by, "{named}");
        let selection = Selection {
            only_session: Some(session),
            model: "test/judge",
            rubric: 3,
            daily_limit: 3,
            ..Selection::default()
        };
        let claimed = db
            .eval()
            .claim_input(case.actor, fx.executor, selection)
            .await?
            .map(|claimed| claimed.item);
        let ready = input.filter(|_| standing == "ready");
        assert_eq!(claimed, ready, "{named}");
        run_on(db, session, clear).await?;
    }
    steps_wait_for_the_step_before(&fx).await?;
    work_is_ready_from_the_end_of_a_pause(&fx).await?;
    an_older_build_says_nothing_about_a_loop(&fx).await?;
    fx.db.cleanup().await
}

async fn steps_wait_for_the_step_before(fx: &Fixture) -> anyhow::Result<()> {
    let db = &fx.persist;
    let (session, _) = fx.session("interactive").await?;
    for statement in [step("first", 0), step("second", 1)] {
        run_on(db, session, &statement).await?;
    }
    let names = |said: Vec<Standing>| said.into_iter().map(|row| row.0).collect::<Vec<_>>();
    let before = standings(db, session, "fleet_steerer").await?;
    assert_eq!(names(before), ["ready", "waiting"]);
    let take = || async {
        db.eval()
            .claim_input("fleet_steerer", fx.executor, Selection::default())
            .await
    };
    let first = take()
        .await?
        .ok_or_else(|| anyhow::anyhow!("the first step was not claimed"))?;
    assert!(take().await?.is_none());
    assert!(first.finish(db, Completion::Empty).await?);
    let after = standings(db, session, "fleet_steerer").await?;
    assert_eq!(names(after), ["ready"]);
    assert!(take().await?.is_some());
    Ok(())
}

async fn work_is_ready_from_the_end_of_a_pause(fx: &Fixture) -> anyhow::Result<()> {
    let db = &fx.persist;
    sqlx::query("UPDATE state.boots SET started_at = now() - interval '1 day'")
        .execute(db.pool())
        .await?;
    let (session, _) = fx.session("interactive").await?;
    for statement in [
        "DELETE FROM state.session_work WHERE session_id = $1".to_owned(),
        "INSERT INTO state.session_resource_pause (resource, until_at)
         VALUES ('session/' || $1, now() - interval '1 minute')"
            .to_owned(),
        queue("turn_judge", "closed", 1, "now() - interval '3 hours'"),
    ] {
        run_on(db, session, &statement).await?;
    }
    let waited: f64 = sqlx::query_scalar(
        "SELECT EXTRACT(EPOCH FROM now() - ready_since)::float8 FROM state.session_work_standing
          WHERE session_id = $1 AND standing = 'ready'",
    )
    .bind(session)
    .fetch_one(db.pool())
    .await?;
    assert!((55.0..120.0).contains(&waited), "{waited}");
    Ok(())
}

async fn an_older_build_says_nothing_about_a_loop(fx: &Fixture) -> anyhow::Result<()> {
    let db = &fx.persist;
    let older = executor(db).await?;
    heartbeat(db, older.machine, 5.0).await?;
    sqlx::query("UPDATE state.boots SET expected_workers = ARRAY['judge_worker'] WHERE id = $1")
        .bind(older.boot_id)
        .execute(db.pool())
        .await?;
    let off = WorkerRow {
        boot_id: Some(fx.executor.boot_id),
        last_skip: Some(Skip::ToggleOff.as_str().to_owned()),
        ..blank_row(&super::super::TURN)
    };
    db.upsert_worker_rows(fx.executor.machine, &[off]).await?;
    let said: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT held_by FROM state.session_work_standing
          WHERE actor = 'turn_judge' AND standing = 'off'",
    )
    .fetch_all(db.pool())
    .await?;
    assert_eq!(said, ["switched_off"]);
    Ok(())
}

struct Loop {
    worker: Worker,
    executor: Executor,
}

impl Loop {
    async fn on(fx: &Fixture, executor: Executor, on: bool) -> anyhow::Result<Self> {
        let config = crate::config::ProxyConfig::for_tests_in_memory();
        let state = AppState::new(config).await?;
        let mut toggles = (*state.in_force.toggles()).clone();
        toggles.steerer = on;
        state.in_force.set_toggles(toggles);
        let worker = Worker {
            bundles: Default::default(),
            swept: Default::default(),
            actor: Actor::Delivery,
            state,
            db: fx.persist.clone().as_machine(executor.machine),
        };
        Ok(Self { worker, executor })
    }

    async fn take(&self) -> anyhow::Result<Result<Option<i64>, Refusal>> {
        crate::mike_state::set_current_boot(self.executor.boot_id);
        let taken = self.worker.take().await;
        let skip = taken.as_ref().err().map(|refusal| refusal.skip);
        let row = WorkerRow {
            boot_id: Some(self.executor.boot_id),
            last_skip: skip.map(|skip| skip.as_str().to_owned()),
            ..blank_row(&DELIVERY)
        };
        self.worker
            .db
            .upsert_worker_rows(self.executor.machine, &[row])
            .await?;
        Ok(taken.map(|input| input.map(|input| input.item)))
    }
}

async fn delivery_figures(db: &PersistHandle) -> anyhow::Result<(Option<i64>, Vec<String>)> {
    db.read_actor_work()
        .await?
        .into_iter()
        .find(|row| row.actor == "steering_delivery")
        .map(|row| (row.ready, row.problems))
        .ok_or_else(|| anyhow::anyhow!("no steering_delivery row"))
}

#[tokio::test]
async fn delivery_is_ready_only_where_its_session_runs() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let db = &fx.persist;
    let a = fx.executor;
    let b = executor(db).await?;
    for (machine, beaten) in [(a.machine, 200.0), (b.machine, 5.0)] {
        heartbeat(db, machine, beaten).await?;
    }
    sqlx::query("UPDATE state.boots SET started_at = now() - interval '2 hours'")
        .execute(db.pool())
        .await?;
    let (session, _) = fx.session("interactive").await?;
    let hosted = format!(
        "UPDATE sessions.sessions SET machine_uuid = '{}' WHERE id = $1",
        a.machine
    );
    run_on(db, session, &hosted).await?;
    let overdue = queue("steering_delivery", "a", 1, "now() - interval '1 hour'");
    run_on(db, session, &overdue).await?;
    let standing = || async { standings(db, session, "steering_delivery").await };
    let held = |held_by: &str| ("off".to_owned(), Some(held_by.to_owned()));

    let elsewhere = Loop::on(&fx, b, true).await?;
    assert_eq!(elsewhere.take().await?, Ok(None));
    let down = standing().await?;
    assert_eq!((down[0].0.clone(), down[0].1.clone()), held("host_down"));
    assert_eq!(delivery_figures(db).await?, (Some(0), Vec::new()));

    heartbeat(db, a.machine, 5.0).await?;
    let switched_off = Loop::on(&fx, a, false).await?;
    assert_eq!(switched_off.take().await?, Err(Skip::ToggleOff.into()));
    assert_eq!(elsewhere.take().await?, Ok(None));
    let off = standing().await?;
    assert_eq!((off[0].0.clone(), off[0].1.clone()), held("switched_off"));
    assert_eq!(delivery_figures(db).await?, (Some(0), Vec::new()));

    let here = Loop::on(&fx, a, true).await?;
    sqlx::query("UPDATE state.workers SET last_skip = NULL WHERE machine_uuid = $1")
        .bind(a.machine)
        .execute(db.pool())
        .await?;
    let ready = standing().await?;
    assert_eq!(ready[0].0, "ready");
    assert_eq!(
        delivery_figures(db).await?,
        (Some(1), vec!["ready_not_taken".to_owned()])
    );
    assert_eq!(elsewhere.take().await?, Ok(None));
    assert_eq!(here.take().await?, Ok(ready[0].2));
    fx.db.cleanup().await
}
