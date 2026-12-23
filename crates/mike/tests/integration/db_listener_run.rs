use std::str::FromStr;
use std::time::Duration;

use sqlx::postgres::PgConnectOptions;
use sqlx::{AssertSqlSafe, ConnectOptions, PgConnection, PgPool};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use crate::test_db::TestDb;

use mike::db_listener::{ConfigReloader, run};
use mike::mike_state::listener::{self as listener_state, ListenerState};
use mike::store::models::{ProxyEvent, ResyncReason, RowChangedOp, RowChangedTable};

fn assert_resync_required(event: ProxyEvent, reason: ResyncReason) -> anyhow::Result<()> {
    match event {
        ProxyEvent::ResyncRequired { reason: r } => {
            assert_eq!(r, reason);
            Ok(())
        }
        other => anyhow::bail!("unexpected variant: {other:?}"),
    }
}

async fn recv_consolidation_runs_insert(
    rx: &mut broadcast::Receiver<ProxyEvent>,
    id: i64,
) -> anyhow::Result<()> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        anyhow::ensure!(
            !remaining.is_zero(),
            "timed out waiting for consolidation_runs RowChanged"
        );
        let event = tokio::time::timeout(remaining, rx.recv())
            .await
            .map_err(|_| {
                anyhow::anyhow!("timed out waiting for consolidation_runs RowChanged")
            })??;
        if let ProxyEvent::RowChanged {
            table, id: eid, op, ..
        } = &event
            && *table == RowChangedTable::ConsolidationRuns
            && eid == &id.to_string()
        {
            assert_eq!(*op, RowChangedOp::Insert);
            return Ok(());
        }
    }
}

async fn insert_consolidation_run(pool: &PgPool) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.consolidation_runs (run_kind_id, trigger_id, status_id, started_at)
         SELECT k.id, t.id, s.id, now()
           FROM memory.consolidation_run_kinds k,
                memory.consolidation_triggers t,
                memory.consolidation_run_statuses s
          WHERE k.code = 'session' AND t.code = 'manual' AND s.code = 'running'
         RETURNING id",
    )
    .fetch_one(pool)
    .await?)
}

#[tokio::test]
async fn run_establishes_listener_and_forwards_consolidation_runs_insert() -> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping db_listener run() establishment test");
        return Ok(());
    };
    let handle = test_db.acquire_isolated().await?;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .connect(&handle.database_url)
        .await?;

    let (tx, mut rx) = broadcast::channel(16);
    let shutdown = CancellationToken::new();
    let task_shutdown = shutdown.clone();
    let join = tokio::spawn(run(
        handle.database_url.clone(),
        tx,
        ConfigReloader::default(),
        task_shutdown,
    ));

    let first = tokio::time::timeout(Duration::from_secs(5), rx.recv())
        .await
        .map_err(|_| anyhow::anyhow!("timed out waiting for ListenerEstablishment"))??;
    assert_resync_required(first, ResyncReason::ListenerEstablishment)?;

    let run_id = insert_consolidation_run(&pool).await?;

    recv_consolidation_runs_insert(&mut rx, run_id).await?;

    shutdown.cancel();
    let join_result = tokio::time::timeout(Duration::from_secs(5), join)
        .await
        .map_err(|_| anyhow::anyhow!("run() did not exit within 5s of shutdown"))?;
    join_result??;

    pool.close().await;
    handle.cleanup().await?;
    Ok(())
}

async fn wait_for_listener(state: ListenerState) -> anyhow::Result<()> {
    let mut states = listener_state::subscribe();
    tokio::time::timeout(
        Duration::from_secs(10),
        states.wait_for(|fact| fact.is_some_and(|fact| fact.state == state)),
    )
    .await
    .map_err(|_| anyhow::anyhow!("the listener never became {}", state.as_str()))??;
    Ok(())
}

async fn refuse_connections(
    admin: &mut PgConnection,
    database: &str,
    refused: bool,
) -> anyhow::Result<()> {
    sqlx::query(AssertSqlSafe(format!(
        "ALTER DATABASE \"{database}\" ALLOW_CONNECTIONS {}",
        !refused
    )))
    .execute(admin)
    .await?;
    Ok(())
}

async fn end_listener_session(admin: &mut PgConnection, database: &str) -> anyhow::Result<()> {
    let ended: i64 = sqlx::query_scalar(
        "SELECT count(*) FILTER (WHERE pg_terminate_backend(pid))
           FROM pg_stat_activity
          WHERE datname = $1 AND query LIKE 'LISTEN %row_changed%'",
    )
    .bind(database)
    .fetch_one(admin)
    .await?;
    anyhow::ensure!(ended == 1, "expected one LISTEN session, ended {ended}");
    Ok(())
}

#[tokio::test]
async fn run_database_refuses_the_reconnect_announces_recovery_once_it_is_back()
-> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping db_listener outage test");
        return Ok(());
    };
    let handle = test_db.acquire_isolated().await?;
    let options = PgConnectOptions::from_str(&handle.database_url)?;
    let database = options.get_database().unwrap_or_default().to_string();
    let mut admin = options.database("postgres").connect().await?;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .min_connections(1)
        .max_connections(1)
        .connect(&handle.database_url)
        .await?;

    let (tx, mut rx) = broadcast::channel(16);
    let shutdown = CancellationToken::new();
    let join = tokio::spawn(run(
        handle.database_url.clone(),
        tx,
        ConfigReloader::default(),
        shutdown.clone(),
    ));
    let first = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await??;
    assert_resync_required(first, ResyncReason::ListenerEstablishment)?;

    refuse_connections(&mut admin, &database, true).await?;
    end_listener_session(&mut admin, &database).await?;
    wait_for_listener(ListenerState::BackingOff).await?;
    insert_consolidation_run(&pool).await?;
    refuse_connections(&mut admin, &database, false).await?;

    let after_outage = tokio::time::timeout(Duration::from_secs(10), rx.recv())
        .await
        .map_err(|_| {
            anyhow::anyhow!("nothing said that changes made during the outage were missed")
        })??;
    assert_resync_required(after_outage, ResyncReason::Recovery)?;
    wait_for_listener(ListenerState::Connected).await?;
    let after_id = insert_consolidation_run(&pool).await?;
    recv_consolidation_runs_insert(&mut rx, after_id).await?;

    shutdown.cancel();
    tokio::time::timeout(Duration::from_secs(5), join).await???;
    pool.close().await;
    handle.cleanup().await?;
    Ok(())
}
