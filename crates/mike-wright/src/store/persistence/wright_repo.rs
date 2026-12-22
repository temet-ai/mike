use std::ops::Deref;

use super::PersistHandle;

#[derive(Clone, Copy)]
pub struct WrightDb<'a>(&'a PersistHandle);

impl Deref for WrightDb<'_> {
    type Target = PersistHandle;

    fn deref(&self) -> &PersistHandle {
        self.0
    }
}

pub trait WrightPersist {
    fn wright(&self) -> WrightDb<'_>;
}

impl WrightPersist for PersistHandle {
    fn wright(&self) -> WrightDb<'_> {
        WrightDb(self)
    }
}
