use std::time::Duration;

use super::SWEEP_INTERVAL;
use super::label_tick::LABEL_EVERY_TICKS;
use crate::store::persistence::PersistHandle;
use crate::worker_state::{Cadence, WorkerRecord, WorkerSpec};

pub const WORKER: WorkerSpec = WorkerSpec::new("quiescence_worker", Cadence::Every(SWEEP_INTERVAL))
    .role(&crate::worker_roles::STEERER);

pub const LABELS: WorkerSpec = WorkerSpec::new(
    "quiescence_worker:labels",
    Cadence::Every(Duration::from_secs(
        SWEEP_INTERVAL.as_secs() * LABEL_EVERY_TICKS,
    )),
)
.role(&crate::worker_roles::EVAL);

#[derive(Clone)]
pub struct Records {
    pub main: WorkerRecord,
    pub labels: WorkerRecord,
}

impl Records {
    pub async fn open(persist: &PersistHandle) -> Self {
        Self {
            main: crate::worker_state::find_or_open(Some(persist), WORKER).await,
            labels: crate::worker_state::find_or_open(Some(persist), LABELS).await,
        }
    }
}
