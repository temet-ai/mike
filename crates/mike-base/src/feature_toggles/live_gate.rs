use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::FeatureToggles;
use crate::mike_state::InForce;

pub const TOGGLE_POLL: Duration = Duration::from_secs(2);

pub async fn wait_until_on_recorded(
    toggles: &InForce,
    on: impl Fn(&FeatureToggles) -> bool,
    shutdown: &CancellationToken,
    record: &crate::worker_state::WorkerRecord,
) -> bool {
    loop {
        if on(&toggles.toggles()) {
            return true;
        }
        record.skipped(crate::worker_state::Skip::ToggleOff);
        tokio::select! {
            biased;
            () = shutdown.cancelled() => return false,
            () = tokio::time::sleep(TOGGLE_POLL) => {}
        }
    }
}
