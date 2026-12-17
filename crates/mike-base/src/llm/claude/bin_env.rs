use std::path::Path;
use std::sync::{Mutex, PoisonError};

static POINTED_AT: Mutex<Option<String>> = Mutex::new(None);

pub struct BinEnv {
    prior: Option<String>,
}

fn swap(bin: Option<String>) -> Option<String> {
    let mut slot = POINTED_AT.lock().unwrap_or_else(PoisonError::into_inner);
    std::mem::replace(&mut *slot, bin)
}

pub(super) fn pointed_at() -> Option<String> {
    POINTED_AT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

impl BinEnv {
    pub fn point_at(bin: &Path) -> Self {
        Self {
            prior: swap(Some(bin.display().to_string())),
        }
    }
}

impl Drop for BinEnv {
    fn drop(&mut self) {
        swap(self.prior.take());
    }
}
