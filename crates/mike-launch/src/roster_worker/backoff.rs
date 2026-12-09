use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::state_store::{MemoKind, MemoView, Read, prime_session};

const SUBKEY: &str = "roster";
const PRIME_BUDGET: Duration = Duration::from_secs(2);

static BACKOFF: MemoView<Backoff> = MemoView::new(MemoKind::SideCallBackoff);

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Backoff {
    until: DateTime<Utc>,
}

pub async fn is_held(session: &str, now: DateTime<Utc>) -> bool {
    prime_session(session, PRIME_BUDGET).await;
    holds(session, now)
}

pub fn holds(session: &str, now: DateTime<Utc>) -> bool {
    matches!(BACKOFF.get(session, SUBKEY), Read::Known(Some(held)) if held.until > now)
}

pub fn hold_until(session: &str, until: DateTime<Utc>) {
    BACKOFF.put(session, SUBKEY, Backoff { until }, Some(until));
}
