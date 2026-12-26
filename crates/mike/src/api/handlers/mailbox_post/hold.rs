use std::time::Duration;

use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::lanes::Turn;
use crate::base_state::BaseState;
use crate::launch::fleet::decisions::wake::{HoldCandidate, Mail, hold_candidate};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;

use super::SendContext;

const FIRST_RETRY: Duration = Duration::from_millis(500);
const LONGEST_WAIT: Duration = Duration::from_secs(60);

pub(crate) struct Letter {
    pub(crate) message_uuid: Uuid,
    pub(crate) to: Uuid,
    pub(crate) from: Option<Uuid>,
    pub(crate) in_reply_to_id: Option<i64>,
    pub(crate) body: String,
    pub(crate) sender_label: Option<String>,
}

impl Letter {
    pub(super) async fn of_send(
        handle: &PersistHandle,
        ctx: &SendContext<'_>,
        in_reply_to_id: Option<i64>,
    ) -> Self {
        let sender_label = match ctx.from_session_uuid {
            Some(from) => handle.fleet().sender_label(from).await,
            None => None,
        };
        Self {
            message_uuid: ctx.message_uuid,
            to: ctx.to_session_uuid,
            from: ctx.from_session_uuid,
            in_reply_to_id,
            body: ctx.body.message.clone(),
            sender_label,
        }
    }

    fn mail(&self) -> Mail<'_> {
        Mail {
            to: self.to,
            from: self.from,
            in_reply_to_id: self.in_reply_to_id,
            body: &self.body,
            sender_label: self.sender_label.as_deref(),
            message_uuid: Some(self.message_uuid),
        }
    }
}

pub(crate) struct Hold {
    letter: Letter,
    check: Option<HoldCandidate>,
    is_behind: bool,
    shutdown: CancellationToken,
}

impl Hold {
    pub(crate) async fn of(state: &BaseState, letter: Letter, turn: &Turn) -> Self {
        let check = hold_candidate(state, &letter.mail()).await;
        Self {
            letter,
            check,
            is_behind: turn.is_behind(),
            shutdown: state.shutdown(),
        }
    }

    pub(crate) fn inserts_held(&self) -> bool {
        self.is_behind || self.check.as_ref().is_some_and(HoldCandidate::applies)
    }

    pub(crate) fn waits(&self) -> bool {
        self.is_behind || self.check.is_some()
    }

    pub(crate) async fn settle(self, handle: &PersistHandle, turn: &Turn) -> bool {
        let held = match &self.check {
            Some(check) => check.decide(handle, &self.letter.mail()).await,
            None => false,
        };
        turn.arrives().await;
        if held || !self.inserts_held() {
            return held;
        }
        !self.release(handle).await
    }

    async fn release(&self, handle: &PersistHandle) -> bool {
        let message_uuid = self.letter.message_uuid;
        let mut wait = FIRST_RETRY;
        while let Err(e) = handle.launch().release_held_message(message_uuid).await {
            tracing::warn!(error = %e, %message_uuid, retry_in = ?wait, "post_session_message: releasing a provisionally held message failed");
            tokio::select! {
                biased;
                () = self.shutdown.cancelled() => return false,
                () = tokio::time::sleep(wait) => {}
            }
            wait = (wait * 2).min(LONGEST_WAIT);
        }
        true
    }
}
