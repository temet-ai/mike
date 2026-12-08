use std::sync::LazyLock;
use std::time::Duration;

use tokio::sync::watch;

static CURRENT: LazyLock<watch::Sender<Option<i64>>> = LazyLock::new(|| watch::channel(None).0);

pub fn current_boot() -> Option<i64> {
    *CURRENT.borrow()
}

pub fn set_current_boot(boot_id: i64) {
    CURRENT.send_replace(Some(boot_id));
}

pub fn subscribe_boot() -> watch::Receiver<Option<i64>> {
    CURRENT.subscribe()
}

pub async fn wait_for_boot(limit: Duration) -> Option<i64> {
    let mut seen = CURRENT.subscribe();
    let found = tokio::time::timeout(limit, seen.wait_for(Option::is_some)).await;
    match found {
        Ok(Ok(boot)) => *boot,
        _ => current_boot(),
    }
}

#[cfg(any(test, feature = "test-seams"))]
pub fn clear_current_boot_for_tests() {
    CURRENT.send_replace(None);
}
