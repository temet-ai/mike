use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::llm::decisions::trace::{self, Delivery};
use crate::store::persistence::{PersistError, PersistHandle};

pub const CONSUMER: &str = "launcher_status";
const EFFECTS_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shown {
    pub attempt_id: Uuid,
    pub status_digest: String,
}

impl Shown {
    pub fn of(attempt_id: Uuid, status: &str) -> Self {
        Self {
            attempt_id,
            status_digest: hex::encode(Sha256::digest(status)),
        }
    }

    pub fn is_well_formed(&self) -> bool {
        self.status_digest.len() == 64 && self.status_digest.bytes().all(|b| b.is_ascii_hexdigit())
    }
}

#[derive(Debug, Clone)]
enum AnsweredBy {
    ThisProcess(PersistHandle),
    Serve(String),
}

#[derive(Debug, Clone)]
pub struct Dialog {
    name: String,
    answer: Option<(Uuid, AnsweredBy)>,
}

impl Dialog {
    pub fn read_off(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            answer: None,
        }
    }

    pub fn answered_here(name: &str, attempt: Option<Uuid>, persist: &PersistHandle) -> Self {
        Self {
            name: name.to_owned(),
            answer: attempt.map(|id| (id, AnsweredBy::ThisProcess(persist.clone()))),
        }
    }

    pub fn answered_by_serve(name: &str, attempt: Option<Uuid>, base: &str) -> Self {
        Self {
            name: name.to_owned(),
            answer: attempt.map(|id| (id, AnsweredBy::Serve(base.to_owned()))),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub async fn was_shown_in(&self, status: &str) {
        let Some((attempt, by)) = &self.answer else {
            return;
        };
        let shown = Shown::of(*attempt, status);
        let failed = match by {
            AnsweredBy::ThisProcess(persist) => confirm(persist, &shown)
                .await
                .err()
                .map(|error| error.to_string()),
            AnsweredBy::Serve(base) => super::blocked_remote::report(base, &shown).await.err(),
        };
        if let Some(why) = failed {
            tracing::warn!(%why, %attempt, "blocked dialog: its use was not recorded");
        }
    }
}

pub fn destination(attempt: Uuid) -> String {
    format!("attempt:{attempt}")
}

pub async fn confirm(persist: &PersistHandle, shown: &Shown) -> Result<u64, PersistError> {
    trace::settled_within(persist, EFFECTS_WAIT).await;
    let receipt = format!("{CONSUMER}:{}", shown.status_digest);
    let arrived = Delivery::arrived(CONSUMER, destination(shown.attempt_id), receipt, Utc::now());
    trace::confirm(persist, &[arrived]).await
}

#[cfg(test)]
#[path = "blocked_shown_tests.rs"]
mod tests;
