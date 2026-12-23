use super::*;

#[tokio::test]
async fn run_retries_connect_failure_until_shutdown_cancelled() -> anyhow::Result<()> {
    let (tx, _rx) = broadcast::channel(8);
    let shutdown = CancellationToken::new();
    let task_shutdown = shutdown.clone();
    let join = tokio::spawn(run(
        "not-a-valid-postgres-url".to_string(),
        tx,
        ConfigReloader::default(),
        task_shutdown,
    ));

    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(
        !join.is_finished(),
        "run() must not exit on a connect failure — it should still be retrying"
    );

    shutdown.cancel();
    let join_result = tokio::time::timeout(Duration::from_secs(5), join)
        .await
        .map_err(|_| anyhow::anyhow!("run() did not exit within 5s of shutdown"))?;
    join_result??;
    Ok(())
}

#[tokio::test]
async fn run_shutdown_while_the_database_does_not_answer_returns_at_once() -> anyhow::Result<()> {
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let database_url = format!("postgres://nobody@{}/silent", silent.local_addr()?);
    let (tx, _rx) = broadcast::channel(8);
    let shutdown = CancellationToken::new();
    let join = tokio::spawn(run(
        database_url,
        tx,
        ConfigReloader::default(),
        shutdown.clone(),
    ));
    let _connecting = silent.accept().await?;

    shutdown.cancel();
    tokio::time::timeout(Duration::from_secs(2), join)
        .await
        .map_err(|_| anyhow::anyhow!("run() waited for the database after shutdown"))???;
    Ok(())
}
