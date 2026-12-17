use super::SWEEP_INTERVAL;
use crate::store::persistence::PersistHandle;
use crate::worker_state::{Cadence, WorkerRecord, WorkerSpec};

pub const WORKER: WorkerSpec = WorkerSpec::new("quiescence_worker", Cadence::Every(SWEEP_INTERVAL))
    .role(&crate::worker_roles::STEERER);

#[derive(Clone)]
pub struct Records {
    pub main: WorkerRecord,
}

impl Records {
    pub async fn open(persist: &PersistHandle) -> Self {
        Self {
            main: crate::worker_state::find_or_open(Some(persist), WORKER).await,
        }
    }
}
