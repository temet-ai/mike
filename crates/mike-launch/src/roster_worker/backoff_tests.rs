use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use uuid::Uuid;

use super::backoff::{hold_until, holds, is_held};
use crate::state_store::writer::flush_once;
use crate::state_store::{prime_session, queue, session_memos};
use crate::store::persistence::state::PgStateSink;
use crate::store::persistence::test_support::acquire_ephemeral_db;

#[tokio::test]
async fn roster_backoff_survives_restart() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = db.persist().await?;
    queue().set_accepting(true);
    let session = Uuid::new_v4().to_string();
    let until = Utc::now() + chrono::Duration::minutes(30);

    hold_until(&session, until);
    assert!(holds(&session, Utc::now()));
    let sink = PgStateSink {
        persist: persist.clone(),
        machine: Uuid::new_v4(),
    };
    flush_once(queue(), &sink, false).await;
    assert!(queue().is_empty());

    session_memos().forget_all();
    session_memos().install_source(Arc::new(persist.clone()));
    assert!(!holds(&session, Utc::now()));
    assert!(
        prime_session(&session, Duration::from_secs(5))
            .await
            .known()
    );
    assert!(is_held(&session, Utc::now()).await);
    assert!(!is_held(&session, until + chrono::Duration::seconds(1)).await);
    Ok(())
}
