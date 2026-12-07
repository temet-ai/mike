use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use uuid::Uuid;

use super::RosterDeliveries;
use super::deliveries_tests::captured_peer;
use crate::api::workspace::briefing::RosterDelivery;
use crate::state_store::writer::flush_once;
use crate::state_store::{prime_session, queue, session_memos};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::state::PgStateSink;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db};

async fn connect() -> anyhow::Result<(PersistHandle, TestDbHandle)> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    Ok((PersistHandle::connect(&db.database_url).await?, db))
}

#[tokio::test]
async fn roster_delivered_survives_reopen() -> anyhow::Result<()> {
    let (persist, _db) = connect().await?;
    queue().set_accepting(true);
    let session = Uuid::new_v4().to_string();
    let roster = vec![captured_peer()];
    let deliveries = RosterDeliveries;
    let first = deliveries.next_for_proxy(&session, None, &roster, Utc::now());
    let Some(update) = first.update() else {
        anyhow::bail!("the first delivery must carry a roster");
    };
    deliveries.record_proxy_delivery(&session, update.delivered.clone());
    let sink = PgStateSink {
        persist: persist.clone(),
        machine: Uuid::new_v4(),
    };
    flush_once(queue(), &sink, false).await;
    assert!(queue().is_empty());

    session_memos().forget_all();
    session_memos().install_source(Arc::new(persist.clone()));
    assert!(deliveries.state_unknown(&session));
    assert_eq!(
        deliveries.next_for_proxy(&session, None, &roster, Utc::now()),
        RosterDelivery::Unchanged
    );
    assert!(
        prime_session(&session, Duration::from_secs(5))
            .await
            .known()
    );
    assert!(!deliveries.state_unknown(&session));
    assert!(deliveries.has_delivered(&session));
    assert_eq!(
        deliveries.next_for_proxy(&session, None, &roster, Utc::now()),
        RosterDelivery::Unchanged
    );
    Ok(())
}
