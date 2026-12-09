use std::sync::{PoisonError, RwLock};

use serde::Serialize;
use uuid::Uuid;

use super::PersistHandle;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MachineRef {
    pub uuid: Uuid,
    pub name: Option<String>,
}

impl MachineRef {
    pub fn from_parts(uuid: Option<Uuid>, name: Option<String>) -> Option<Self> {
        uuid.map(|uuid| Self { uuid, name })
    }
}

#[derive(Default)]
struct HostMachineSlot(RwLock<Option<Uuid>>);

impl PersistHandle {
    pub fn set_host_machine(&self, machine: Uuid) {
        let slot = &self.memo::<HostMachineSlot>().0;
        let mut held = slot.write().unwrap_or_else(PoisonError::into_inner);
        if held.is_some_and(|current| current != machine) {
            tracing::debug!(%machine, "the host machine on this handle was replaced");
        }
        *held = Some(machine);
    }

    pub fn host_machine(&self) -> Option<Uuid> {
        *self
            .memo::<HostMachineSlot>()
            .0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
    }

    #[must_use]
    pub fn as_machine(mut self, machine: Uuid) -> Self {
        self.memos = Default::default();
        self.llm_leases = super::worker_leases::LeaseMemo::default();
        self.set_host_machine(machine);
        self
    }
}
