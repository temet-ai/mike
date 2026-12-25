use crate::store::persistence::web_repo::WebPersist as _;
use chrono::{Duration, Utc};
use uuid::Uuid;

use super::attended::Attended;
use super::context::{Machine, Program};
use super::reconcile::{GRACE, Liveness, Verdict, judge, reconcile, settle};
use super::test_support::{HOST, Rig};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::wright::{Inserted, LiveRun, NewInvestigation};

fn me() -> Machine {
    Machine {
        host: HOST.to_owned(),
        uuid: None,
    }
}

fn row(state: &str, host: &str, pid: Option<i32>, deadline_in: Duration) -> LiveRun {
    LiveRun {
        id: 1,
        session_uuid: ATTENDED,
        state: state.to_owned(),
        host: host.to_owned(),
        machine_uuid: None,
        pid,
        deadline_at: Utc::now() + deadline_in,
        machine_down: false,
        machine_restarted: false,
    }
}

fn yes(_: i32) -> bool {
    true
}

fn no(_: i32) -> bool {
    false
}

const ATTENDED: Uuid = Uuid::from_u128(1);

fn attended(session: Uuid) -> bool {
    session == ATTENDED
}

fn nobody(_: Uuid) -> bool {
    false
}

const ALIVE: Liveness = Liveness {
    starter: yes,
    sandbox: yes,
    attended: nobody,
};
const DEAD: Liveness = Liveness {
    starter: no,
    sandbox: no,
    attended: nobody,
};

#[test]
fn investigate_judge_reconciles_dead_or_uncertain_rows_of_this_machine() {
    let now = Utc::now();
    let soon = Duration::minutes(10);
    assert_eq!(
        judge(&row("starting", HOST, Some(9), soon), &me(), now, &ALIVE),
        Verdict::Keep
    );
    assert!(
        matches!(judge(&row("starting", HOST, Some(9), soon), &me(), now, &DEAD), Verdict::Reconcile(r) if r.contains("launch uncertain"))
    );
    assert!(matches!(
        judge(&row("starting", HOST, None, soon), &me(), now, &ALIVE),
        Verdict::Reconcile(_)
    ));
    assert!(
        matches!(judge(&row("running", HOST, Some(9), soon), &me(), now, &DEAD), Verdict::Reconcile(r) if r.contains("gone"))
    );
    let overdue = -(GRACE + Duration::minutes(1));
    assert!(matches!(
        judge(&row("running", HOST, Some(9), overdue), &me(), now, &ALIVE),
        Verdict::KillThenReconcile(9, r) if r.contains("outlived")
    ));
    assert!(matches!(
        judge(&row("starting", HOST, Some(9), overdue), &me(), now, &ALIVE),
        Verdict::Reconcile(_)
    ));
}

#[test]
fn judge_run_this_mike_still_attends_is_kept_until_deadline_and_grace() {
    let now = Utc::now();
    let live = Liveness { attended, ..DEAD };
    let ended = row("running", HOST, Some(9), Duration::minutes(10));
    assert_eq!(judge(&ended, &me(), now, &live), Verdict::Keep);
    let overdue = row("running", HOST, Some(9), -(GRACE + Duration::minutes(1)));
    assert!(matches!(
        judge(&overdue, &me(), now, &live),
        Verdict::Reconcile(_)
    ));
}

#[test]
fn investigate_judge_waits_for_another_machine_until_deadline_and_grace() {
    let now = Utc::now();
    assert_eq!(
        judge(
            &row("running", "other-host", Some(9), Duration::minutes(10)),
            &me(),
            now,
            &DEAD
        ),
        Verdict::Keep
    );
    let overdue = -(GRACE + Duration::minutes(1));
    assert!(matches!(
        judge(&row("running", "other-host", Some(9), overdue), &me(), now, &DEAD),
        Verdict::Reconcile(r) if r.contains("other-host")
    ));
}

async fn insert(persist: &PersistHandle, host: &str, pid: i32) -> anyhow::Result<Inserted> {
    insert_on(persist, host, None, pid).await
}

async fn insert_on(
    persist: &PersistHandle,
    host: &str,
    machine_uuid: Option<Uuid>,
    pid: i32,
) -> anyhow::Result<Inserted> {
    Ok(persist
        .web()
        .insert_wright_run(&NewInvestigation {
            mode: "investigate",
            problem_id: None,
            session_uuid: Uuid::new_v4(),
            host,
            machine_uuid,
            owner_pid: pid,
            followup_id: None,
            boot_id: None,
            input_bytes: 0,
            resumed_from: None,
            compares: None,
        })
        .await?)
}

fn dead_pid() -> anyhow::Result<i32> {
    let mut child = std::process::Command::new("/usr/bin/true").spawn()?;
    let pid = i32::try_from(child.id())?;
    child.wait()?;
    Ok(pid)
}

async fn state_of(persist: &PersistHandle, id: i64) -> anyhow::Result<(String, Option<String>)> {
    let run = persist
        .web()
        .wright_run(id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("run {id} vanished"))?;
    Ok((run.state, run.end_reason))
}

#[tokio::test]
async fn investigate_stale_starting_row_is_reconciled_before_a_retry() -> anyhow::Result<()> {
    let rig = Rig::boot(Program::Claude).await?;
    let persist = &rig.ctx.persist;
    let Inserted::Started { id: stale, .. } = insert(persist, HOST, dead_pid()?).await? else {
        anyhow::bail!("the first start was refused");
    };
    assert_eq!(insert(persist, HOST, 1).await?, Inserted::Busy);
    let done = reconcile(persist, &me()).await?;
    assert_eq!(done, vec![stale]);
    let (state, reason) = state_of(persist, stale).await?;
    assert_eq!(state, "reconciled");
    assert!(reason.is_some_and(|r| r.contains("launch uncertain")));
    assert!(matches!(
        insert(persist, HOST, 1).await?,
        Inserted::Started { .. }
    ));
    rig.cleanup().await
}

#[tokio::test]
async fn starting_row_of_this_mike_is_kept_only_while_it_works_on_the_run() -> anyhow::Result<()> {
    let rig = Rig::boot(Program::Claude).await?;
    let persist = &rig.ctx.persist;
    let own = i32::try_from(std::process::id())?;
    let Inserted::Started { id, .. } = insert(persist, HOST, own).await? else {
        anyhow::bail!("the first start was refused");
    };
    let session = persist.web().live_wright_runs().await?[0].session_uuid;
    let attended = Attended::new(session);
    assert!(reconcile(persist, &me()).await?.is_empty());
    drop(attended);
    assert_eq!(reconcile(persist, &me()).await?, vec![id]);
    let (state, reason) = state_of(persist, id).await?;
    assert_eq!(state, "reconciled");
    assert!(reason.is_some_and(|r| r.contains("launch uncertain")));
    rig.cleanup().await
}

#[tokio::test]
async fn investigate_live_row_of_another_machine_blocks_a_start() -> anyhow::Result<()> {
    let rig = Rig::boot(Program::Claude).await?;
    let persist = &rig.ctx.persist;
    let Inserted::Started { id, .. } = insert(persist, "other-host", 4242).await? else {
        anyhow::bail!("the first start was refused");
    };
    assert!(reconcile(persist, &me()).await?.is_empty());
    assert_eq!(insert(persist, HOST, 1).await?, Inserted::Busy);
    sqlx::query(
        "UPDATE wright.investigations SET deadline_at = now() - interval '1 hour' WHERE id = $1",
    )
    .bind(id)
    .execute(persist.pool())
    .await?;
    assert_eq!(reconcile(persist, &me()).await?, vec![id]);
    assert!(matches!(
        insert(persist, HOST, 1).await?,
        Inserted::Started { .. }
    ));
    rig.cleanup().await
}

#[tokio::test]
async fn settle_counts_live_rows_it_keeps_so_the_worker_watches_them() -> anyhow::Result<()> {
    let rig = Rig::boot(Program::Claude).await?;
    let persist = &rig.ctx.persist;
    assert_eq!(settle(persist, &me()).await?.kept, 0);
    let Inserted::Started { id, .. } = insert(persist, "other-host", 4242).await? else {
        anyhow::bail!("the first start was refused");
    };
    let kept = settle(persist, &me()).await?;
    assert_eq!((kept.done.len(), kept.kept), (0, 1));
    sqlx::query(
        "UPDATE wright.investigations SET deadline_at = now() - interval '1 hour' WHERE id = $1",
    )
    .bind(id)
    .execute(persist.pool())
    .await?;
    let ended = settle(persist, &me()).await?;
    assert_eq!((ended.done, ended.kept), (vec![id], 0));
    rig.cleanup().await
}

async fn other_machine(
    persist: &PersistHandle,
    boot_started_secs_ago: i64,
    beat_secs_ago: Option<i64>,
) -> anyhow::Result<Uuid> {
    let machine = Uuid::new_v4();
    sqlx::query("INSERT INTO projects.machines (machine_uuid, name) VALUES ($1, $2)")
        .bind(machine)
        .bind(format!("other-{machine}"))
        .execute(persist.pool())
        .await?;
    sqlx::query(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, started_at, heartbeat_at)
         VALUES ($1, $2, 'shared', now() - make_interval(secs => $3), now() - make_interval(secs => $4))",
    )
    .bind(machine)
    .bind(Uuid::new_v4())
    .bind(f64::from(u32::try_from(boot_started_secs_ago)?))
    .bind(
        beat_secs_ago
            .map(|secs| u32::try_from(secs).map(f64::from))
            .transpose()?,
    )
    .execute(persist.pool())
    .await?;
    Ok(machine)
}

async fn started_run_on(persist: &PersistHandle, machine: Uuid) -> anyhow::Result<i64> {
    let Inserted::Started { id, .. } =
        insert_on(persist, "other-host", Some(machine), 4242).await?
    else {
        anyhow::bail!("the start was refused");
    };
    sqlx::query(
        "UPDATE wright.investigations SET started_at = now() - interval '10 minutes' WHERE id = $1",
    )
    .bind(id)
    .execute(persist.pool())
    .await?;
    Ok(id)
}

#[tokio::test]
async fn wright_reconcile_settles_run_of_restarted_or_down_machine() -> anyhow::Result<()> {
    let rig = Rig::boot(Program::Claude).await?;
    let persist = &rig.ctx.persist;

    let beating = other_machine(persist, 3600, Some(30)).await?;
    let kept = started_run_on(persist, beating).await?;
    assert!(reconcile(persist, &me()).await?.is_empty());
    sqlx::query(
        "UPDATE wright.investigations SET state = 'finished', ended_at = now() WHERE id = $1",
    )
    .bind(kept)
    .execute(persist.pool())
    .await?;

    let restarted = other_machine(persist, 60, Some(30)).await?;
    let run = started_run_on(persist, restarted).await?;
    assert_eq!(reconcile(persist, &me()).await?, vec![run]);
    let (_, reason) = state_of(persist, run).await?;
    assert!(reason.is_some_and(|r| r.contains("restarted")));

    let older_build = other_machine(persist, 60, None).await?;
    let kept = started_run_on(persist, older_build).await?;
    assert!(reconcile(persist, &me()).await?.is_empty());
    sqlx::query(
        "UPDATE wright.investigations SET state = 'finished', ended_at = now() WHERE id = $1",
    )
    .bind(kept)
    .execute(persist.pool())
    .await?;

    let down = other_machine(persist, 3600, Some(240)).await?;
    let run = started_run_on(persist, down).await?;
    assert_eq!(reconcile(persist, &me()).await?, vec![run]);
    let (_, reason) = state_of(persist, run).await?;
    assert!(reason.is_some_and(|r| r.contains("heartbeat")));
    rig.cleanup().await
}
