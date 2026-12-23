use std::time::{Duration, Instant};

use super::{WriteFailure, classify, ledger};
use crate::store::models::{InterceptedRequest, RequestId};
use crate::store::persistence::{HeldPolicy, PersistError, PersistHandle, Recorded};

const FIRST_DELAY: Duration = Duration::from_secs(1);
const MAX_DELAY: Duration = Duration::from_secs(60);
const GIVE_UP_AFTER: Duration = Duration::from_secs(30 * 60);

pub async fn record(
    persist: PersistHandle,
    req: InterceptedRequest,
    held: HeldPolicy,
) -> Option<Recorded> {
    let key = req.id;
    let attempt = persist.record_request(&req, held);
    let recorded = match held {
        HeldPolicy::WriteNow => attempt.await,
        HeldPolicy::Hold | HeldPolicy::HoldForDispatch => persist.unless_away(attempt).await,
    };
    let error = match recorded {
        Ok(recorded) => {
            if matches!(recorded, Recorded::Written(_)) {
                ledger::note_recorded_late(key);
            }
            return Some(recorded);
        }
        Err(error) => error,
    };
    retry_or_give_up(persist, req, &error);
    None
}

fn retry_or_give_up(persist: PersistHandle, req: InterceptedRequest, error: &PersistError) {
    match classify(error) {
        WriteFailure::Temporary(reason) => {
            let key = req.id;
            retry_later(persist, req, &reason);
            ledger::note_kept_by_retry(key);
        }
        other => refused(&persist, &req, error, other.reason()),
    }
}

fn retry_later(persist: PersistHandle, req: InterceptedRequest, reason: &str) {
    let key = req.id;
    tracing::warn!(
        request_id = %key,
        session_id = %req.session_id,
        reason,
        "the request's write did not land yet; retrying"
    );
    if !ledger::is_deferred(key) {
        ledger::defer(key, &req, reason);
    }
    super::at_stop::spawn_retry(retry_until_recorded(persist, key, req));
}

fn refused(persist: &PersistHandle, req: &InterceptedRequest, error: &PersistError, reason: &str) {
    tracing::warn!(
        request_id = %req.id,
        session_id = %req.session_id,
        error = %error,
        "the request's write was refused by the database; it is not recorded"
    );
    give_up(persist, req.id, req, reason);
}

async fn retry_until_recorded(persist: PersistHandle, key: RequestId, req: InterceptedRequest) {
    let started = Instant::now();
    let mut delay = FIRST_DELAY;
    loop {
        super::at_stop::pause_before_retry(delay).await;
        let error = match persist.record_request(&req, HeldPolicy::WriteNow).await {
            Ok(_) => return finish(key, &req),
            Err(error) => error,
        };
        let failure = classify(&error);
        if !matches!(failure, WriteFailure::Temporary(_)) || started.elapsed() >= GIVE_UP_AFTER {
            super::at_stop::note_given_up();
            return give_up(&persist, key, &req, failure.reason());
        }
        delay = (delay * 2).min(MAX_DELAY);
    }
}

fn give_up(persist: &PersistHandle, key: RequestId, req: &InterceptedRequest, reason: &str) {
    persist.request_row_abandoned(key);
    if ledger::is_deferred(key) {
        ledger::note_gave_up(key, reason);
    } else {
        ledger::note_unrecorded(&req.session_id, req.created_at, reason);
    }
}

fn finish(key: RequestId, req: &InterceptedRequest) {
    ledger::note_recorded_late(key);
    tracing::info!(
        request_id = %key,
        session_id = %req.session_id,
        request_at = %req.created_at,
        "recorded a request whose first write attempt had failed"
    );
}
