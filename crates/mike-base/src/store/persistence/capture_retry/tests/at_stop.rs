use std::time::Duration;

use sqlx::postgres::PgPoolOptions;
use sqlx::{Postgres, Transaction};

use super::at_stop::pause_before_retry;
use super::db_tests::{seed_session, shared_handle, with_lock_timeout};
use super::{defer, hurry_retries_at_stop, is_deferred, record, retries_lost_at_stop};
use crate::store::models::{InterceptedRequest, RequestId, RequestStatus};
use crate::store::persistence::pool_classes::PoolClasses;
use crate::store::persistence::test_support::TEST_HOST_MACHINE;
use crate::store::persistence::{HeldPolicy, PersistHandle};
use crate::store::tests::make_test_request;

const AMPLE: Duration = Duration::from_secs(10);

fn finished(id: RequestId, session: &str) -> InterceptedRequest {
    let mut req = make_test_request(Some(id), session);
    req.status = RequestStatus::Complete;
    req.completed_at = Some(chrono::Utc::now());
    req
}

struct WaitingWrite {
    handle: PersistHandle,
    req: InterceptedRequest,
}

impl WaitingWrite {
    async fn behind_a_lock() -> anyhow::Result<Option<(Self, Transaction<'static, Postgres>)>> {
        let Some((handle, url)) = shared_handle().await? else {
            return Ok(None);
        };
        let session = uuid::Uuid::new_v4().to_string();
        let session_db_id = seed_session(&handle, &session).await?;
        let holder = PgPoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await?;
        let mut lock = holder.begin().await?;
        sqlx::query("SELECT 1 FROM sessions.sessions WHERE id = $1 FOR UPDATE")
            .bind(session_db_id)
            .execute(&mut *lock)
            .await?;
        let id = RequestId::from_raw(u64::try_from(handle.reserve_request_id().await?)?);
        let req = finished(id, &session);
        let impatient = with_lock_timeout(&handle, "100ms");
        record(impatient, req.clone(), HeldPolicy::WriteNow).await;
        assert!(is_deferred(req.id));
        Ok(Some((Self { handle, req }, lock)))
    }

    async fn is_written(&self) -> anyhow::Result<bool> {
        Ok(
            sqlx::query_scalar("SELECT EXISTS (SELECT FROM requests.requests WHERE id = $1)")
                .bind(i64::try_from(self.req.id.as_u64())?)
                .fetch_one(self.handle.pool())
                .await?,
        )
    }
}

#[tokio::test]
async fn retries_at_stop_database_answers_again_record_the_request() -> anyhow::Result<()> {
    let Some((waiting, lock)) = WaitingWrite::behind_a_lock().await? else {
        return Ok(());
    };
    lock.rollback().await?;

    hurry_retries_at_stop();
    let lost = retries_lost_at_stop(AMPLE).await;

    assert_eq!((lost, waiting.is_written().await?), (0, true));
    Ok(())
}

#[tokio::test]
async fn retries_at_stop_retry_refused_meanwhile_is_counted_as_lost() -> anyhow::Result<()> {
    let Some((waiting, lock)) = WaitingWrite::behind_a_lock().await? else {
        return Ok(());
    };
    hurry_retries_at_stop();
    let takes_its_id = finished(waiting.req.id, &uuid::Uuid::new_v4().to_string());
    waiting
        .handle
        .record_request(&takes_its_id, HeldPolicy::WriteNow)
        .await?;
    lock.rollback().await?;

    assert_eq!(retries_lost_at_stop(AMPLE).await, 1);
    Ok(())
}

fn gone(raw_id: u64) -> anyhow::Result<(PersistHandle, InterceptedRequest)> {
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(10))
        .connect_lazy("postgres://nobody@127.0.0.1:1/gone")?;
    let handle = PersistHandle::from_pools(PoolClasses::single(pool));
    handle.set_host_machine(TEST_HOST_MACHINE);
    let session = uuid::Uuid::new_v4().to_string();
    let req = make_test_request(Some(RequestId::from_raw(raw_id)), &session);
    Ok((handle, req))
}

#[tokio::test]
async fn retries_at_stop_database_gone_are_counted_as_lost() -> anyhow::Result<()> {
    for raw_id in [71, 72] {
        let (handle, req) = gone(raw_id)?;
        record(handle, req, HeldPolicy::WriteNow).await;
    }

    hurry_retries_at_stop();
    let lost = retries_lost_at_stop(Duration::from_millis(50)).await;

    assert_eq!(lost, 2);
    Ok(())
}

#[tokio::test]
async fn retries_at_stop_first_write_refused_is_not_counted() -> anyhow::Result<()> {
    let (handle, mut req) = gone(75)?;
    req.session_id = "not a session".to_owned();

    hurry_retries_at_stop();
    record(handle, req, HeldPolicy::WriteNow).await;

    assert_eq!(retries_lost_at_stop(AMPLE).await, 0);
    Ok(())
}

#[tokio::test]
async fn retries_at_stop_request_nothing_will_write_does_not_hold_up_the_stop() -> anyhow::Result<()>
{
    let (_, req) = gone(73)?;
    defer(
        req.id,
        &req,
        "the client left before its request was forwarded",
    );

    hurry_retries_at_stop();

    assert_eq!(retries_lost_at_stop(AMPLE).await, 0);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn pause_before_retry_stop_begins_ends_it() -> anyhow::Result<()> {
    let began = tokio::time::Instant::now();
    let pause = tokio::spawn(pause_before_retry(Duration::from_secs(60)));
    tokio::task::yield_now().await;

    hurry_retries_at_stop();
    pause.await?;

    assert_eq!(began.elapsed(), Duration::ZERO);
    Ok(())
}
