use sqlx::Connection as _;

use super::*;
use crate::store::persistence::test_support::acquire_ephemeral_db;

fn places_of_this_test(count: i32, wait: Duration) -> Places {
    let key = uuid::Uuid::new_v4().as_fields().0.cast_signed();
    Places { key, count, wait }
}

async fn login() -> anyhow::Result<PgConnection> {
    connect_admin(&super::super::requirements::admin_url()?).await
}

async fn held(admin: &mut PgConnection, key: i32) -> anyhow::Result<Vec<i32>> {
    Ok(sqlx::query_scalar(
        "SELECT l.objid::int4 FROM pg_locks l JOIN pg_stat_activity a USING (pid)
          WHERE l.locktype = 'advisory' AND l.granted AND l.classid = $1::int4::oid
            AND a.application_name = $2
          ORDER BY 1",
    )
    .bind(key)
    .bind(process_name())
    .fetch_all(admin)
    .await?)
}

async fn until_someone_queues(admin: &mut PgConnection, key: i32) -> anyhow::Result<()> {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !held(admin, key).await?.contains(&QUEUE) {}
        anyhow::Ok(())
    })
    .await?
}

#[tokio::test]
async fn take_every_place_held_waits_until_one_is_free() -> anyhow::Result<()> {
    let places = places_of_this_test(2, Duration::from_secs(30));
    let (mut first, mut second, mut watcher) = (login().await?, login().await?, login().await?);
    places.take(&mut first).await?;
    places.take(&mut second).await?;
    let mut third = login().await?;
    let waiting = tokio::spawn(async move {
        places.take(&mut third).await?;
        anyhow::Ok(third)
    });

    until_someone_queues(&mut watcher, places.key).await?;
    assert_eq!(held(&mut watcher, places.key).await?, [QUEUE, 1, 2]);
    assert!(!waiting.is_finished());

    first.close().await?;
    let _third = waiting.await??;
    assert_eq!(held(&mut watcher, places.key).await?, [1, 2]);
    Ok(())
}

#[tokio::test]
async fn take_a_test_killed_while_it_waits_leaves_the_queue() -> anyhow::Result<()> {
    let places = places_of_this_test(1, Duration::from_secs(600));
    let (mut first, mut killed, mut next) = (login().await?, login().await?, login().await?);
    places.take(&mut first).await?;
    let waiting = tokio::spawn(async move { places.take(&mut killed).await });
    until_someone_queues(&mut next, places.key).await?;

    waiting.abort();
    assert!(waiting.await.is_err_and(|end| end.is_cancelled()));

    next.execute("SET lock_timeout = '10s'").await?;
    sqlx::query("SELECT pg_advisory_lock($1, $2)")
        .bind(places.key)
        .bind(QUEUE)
        .execute(&mut next)
        .await?;
    Ok(())
}

#[tokio::test]
async fn take_no_place_comes_free_names_the_holders() -> anyhow::Result<()> {
    let places = places_of_this_test(1, Duration::from_millis(20));
    let (mut first, mut second) = (login().await?, login().await?);
    places.take(&mut first).await?;

    let Err(refused) = places.take(&mut second).await else {
        anyhow::bail!("a second test got the only place");
    };

    assert_eq!(
        refused.to_string(),
        format!(
            "no place on the test server came free within 20ms; all 1 are held by: {}",
            process_name()
        )
    );
    assert_eq!(held(&mut second, places.key).await?, [1]);
    Ok(())
}

#[tokio::test]
async fn acquire_ephemeral_db_cleaned_up_keeps_its_place_until_the_process_ends()
-> anyhow::Result<()> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("test database is required"))?;
    db.cleanup().await?;

    let held = held(&mut login().await?, TEST_SERVER.key).await?;

    assert_eq!(held.len(), 1, "places held by this process: {held:?}");
    Ok(())
}
