use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use uuid::Uuid;

use super::{Rows, steerer_reminder};
use crate::config::ProxyConfig;
use crate::injection::Admission;
use crate::state::AppState;
use crate::state_store::session::SESSION_CAPACITY;
use crate::state_store::{MemoKind, MemoRow, Primed, Read, prime_session, session_memos};

const BUDGET: Duration = Duration::from_millis(50);

#[tokio::test]
async fn evicted_session_reads_unknown_and_is_primed_again() -> anyhow::Result<()> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let gate = &state.injection_gate;
    let session = Uuid::new_v4().to_string();
    let woke: DateTime<Utc> = Utc::now() - TimeDelta::minutes(10);
    let source = Arc::new(Rows {
        memos: vec![MemoRow {
            session: session.clone(),
            kind: MemoKind::Wake,
            subkey: "steerer".to_owned(),
            value: serde_json::to_value(woke)?,
            expires_at: None,
        }],
        ..Rows::default()
    });
    session_memos().install_source(source.clone());

    assert_eq!(prime_session(&session, BUDGET).await, Primed::Loaded);
    assert_eq!(
        gate.admit_for_request(&session, &steerer_reminder(), &[]),
        Admission::DeliverAndWake
    );

    for _ in 0..SESSION_CAPACITY {
        let other = Uuid::new_v4().to_string();
        assert_eq!(prime_session(&other, BUDGET).await, Primed::Loaded);
    }
    assert!(!session_memos().is_known(&session));
    assert_eq!(
        session_memos().get::<DateTime<Utc>>(&session, MemoKind::Wake, "steerer"),
        Read::Unknown
    );
    assert_eq!(
        gate.admit_for_request(&session, &steerer_reminder(), &[]),
        Admission::DeliverWakeThrottled
    );

    assert_eq!(prime_session(&session, BUDGET).await, Primed::Loaded);
    assert_eq!(
        session_memos().get::<DateTime<Utc>>(&session, MemoKind::Wake, "steerer"),
        Read::Known(Some(Arc::new(woke)))
    );
    assert_eq!(
        gate.admit_for_request(&session, &steerer_reminder(), &[]),
        Admission::DeliverAndWake
    );
    assert_eq!(source.loads(), SESSION_CAPACITY + 2);
    Ok(())
}
