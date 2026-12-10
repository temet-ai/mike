use std::time::Duration;

use chrono::Utc;

use super::{CapturePing, from_error, ping};
use crate::api::handlers::health::capture_outage::{
    CaptureOutageEvent, CaptureOutageTracker, DOWN_AFTER_SLOW_READINGS, OutageReading,
};
use crate::store::persistence::pool_classes::{PoolClassLimits, PoolClassesConfig};
use crate::store::persistence::test_support::{acquire_ephemeral_db, starve_pool};
use crate::store::persistence::{PersistHandle, SchemaPolicy};

const HOLD: Duration = Duration::from_secs(30);

fn limits(max_connections: u32, acquire_timeout_ms: u64) -> PoolClassLimits {
    PoolClassLimits {
        max_connections,
        acquire_timeout_ms,
        statement_timeout_ms: 5_000,
    }
}

fn reading(ping: CapturePing) -> OutageReading {
    match ping {
        CapturePing::Answered => OutageReading::Healthy,
        CapturePing::Slow(reason) => OutageReading::Slow(reason),
        CapturePing::Unreachable(reason) | CapturePing::Rejected(reason) => {
            OutageReading::Failing(reason)
        }
    }
}

#[test]
fn a_pool_timeout_is_slow_and_names_the_capture_pool_and_its_wait() {
    assert_eq!(
        from_error(&sqlx::Error::PoolTimedOut, Duration::from_secs(5)),
        CapturePing::Slow(
            "the database is slow (acquire timed out after 5 s on the capture pool)".to_owned()
        )
    );
}

#[test]
fn only_a_connection_error_says_the_database_does_not_answer() -> anyhow::Result<()> {
    let refused = sqlx::Error::Io(std::io::Error::from(std::io::ErrorKind::ConnectionRefused));
    let CapturePing::Unreachable(reason) = from_error(&refused, Duration::from_secs(5)) else {
        anyhow::bail!("a refused connection is unreachable");
    };
    assert!(reason.starts_with("the database does not answer ("), "{reason}");

    let rejected = from_error(&sqlx::Error::RowNotFound, Duration::from_secs(5));
    let CapturePing::Rejected(reason) = rejected else {
        anyhow::bail!("another error is a rejection, got {rejected:?}");
    };
    assert!(!reason.contains("does not answer"), "{reason}");
    Ok(())
}

#[tokio::test]
async fn a_starved_background_pool_leaves_the_capture_ping_healthy_and_a_starved_capture_pool_is_slow()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let classes = PoolClassesConfig {
        capture: limits(1, 300),
        interactive: limits(1, 300),
        background: limits(1, 300),
    };
    let persist = PersistHandle::connect_classed(
        &db.database_url,
        Duration::from_secs(10),
        &classes,
        SchemaPolicy::Migrate,
    )
    .await?;

    let background = starve_pool(persist.background_pool(), HOLD).await?;
    let mut tracker = CaptureOutageTracker::default();
    for _ in 0..DOWN_AFTER_SLOW_READINGS {
        let ping = ping(&persist, Duration::from_secs(2)).await;
        assert_eq!(ping, CapturePing::Answered);
        assert_eq!(tracker.read(reading(ping), Utc::now()), None);
    }
    background.abort();

    let capture = starve_pool(persist.capture().pool(), HOLD).await?;
    let by_deadline = ping(&persist, Duration::from_millis(100)).await;
    assert_eq!(
        by_deadline,
        CapturePing::Slow(
            "the database is slow (acquire timed out after 100 ms on the capture pool)".to_owned()
        )
    );
    let mut events = Vec::new();
    for _ in 0..DOWN_AFTER_SLOW_READINGS {
        let ping = ping(&persist, Duration::from_secs(2)).await;
        events.extend(tracker.read(reading(ping), Utc::now()));
    }
    capture.abort();

    let [CaptureOutageEvent::Down { reason, .. }] = events.as_slice() else {
        anyhow::bail!("five slow readings announce one outage, got {events:?}");
    };
    assert_eq!(
        reason,
        "the database is slow (acquire timed out after 300 ms on the capture pool)"
    );

    for (_, pool) in persist.class_pools() {
        pool.close().await;
    }
    db.cleanup().await?;
    Ok(())
}
