use std::collections::BTreeSet;
use std::sync::{Mutex, MutexGuard, PoisonError};

use uuid::Uuid;

static ATTENDED: Mutex<BTreeSet<Uuid>> = Mutex::new(BTreeSet::new());

fn sessions() -> MutexGuard<'static, BTreeSet<Uuid>> {
    ATTENDED.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug)]
pub(crate) struct Attended(Uuid);

impl Attended {
    pub(crate) fn new(session: Uuid) -> Self {
        sessions().insert(session);
        Self(session)
    }
}

impl Drop for Attended {
    fn drop(&mut self) {
        sessions().remove(&self.0);
    }
}

pub(crate) fn is_attended(session: Uuid) -> bool {
    sessions().contains(&session)
}
