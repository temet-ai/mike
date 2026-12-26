use crate::store::persistence::{ActiveDbTarget, PersistHandle};

const NOT_KEPT_HERE: &str = "mike runs on its local fallback database, because the shared one could not be reached when it started. The fallback is emptied once its captures are copied back, and labels are not copied. So nothing was stored. Do it again when mike has been restarted with the shared database in reach.";

pub fn labels_are_kept(persist: &PersistHandle) -> Result<(), &'static str> {
    match persist.active_target() {
        ActiveDbTarget::Remote => Ok(()),
        ActiveDbTarget::LocalFallback => Err(NOT_KEPT_HERE),
    }
}
