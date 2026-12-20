pub mod answers;
pub mod execution;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum SubjectRef {
    Session(i64),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActorId {
    pub kind: String,
    pub instance: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkKey {
    pub subject: SubjectRef,
    pub actor: ActorId,
    pub purpose: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Executor {
    pub machine: Uuid,
    pub boot_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkClaim {
    pub id: i64,
    pub key: WorkKey,
    pub generation: i64,
    pub fence: i64,
    pub executor: Executor,
    pub expires_at: DateTime<Utc>,
    pub input_turn_id: Option<i64>,
    pub input_changed_at: DateTime<Utc>,
}

impl WorkClaim {
    pub fn session_id(&self) -> i64 {
        let SubjectRef::Session(id) = self.key.subject;
        id
    }
}
