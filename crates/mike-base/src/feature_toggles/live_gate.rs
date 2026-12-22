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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker_state::{Cadence, WorkerRecord, WorkerSpec};

    const GATED: WorkerSpec =
        WorkerSpec::new("test_gated_worker", Cadence::Event { backstop: None });

    #[tokio::test(start_paused = true)]
    async fn wait_until_on_recorded_wakes_when_the_toggle_flips_on() {
        let toggles = InForce::new(
            FeatureToggles {
                memory_keeper: false,
                ..FeatureToggles::default()
            },
            crate::settings::SettingsOverlay::default(),
        );
        let shutdown = CancellationToken::new();
        let record = WorkerRecord::detached(GATED);
        let waiter = {
            let toggles = toggles.clone();
            let shutdown = shutdown.clone();
            let record = record.clone();
            tokio::spawn(async move {
                wait_until_on_recorded(&toggles, |t| t.memory_keeper, &shutdown, &record).await
            })
        };
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!waiter.is_finished());
        assert_eq!(record.last_skip().as_deref(), Some("toggle_off"));
        toggles.set_toggles(FeatureToggles {
            memory_keeper: true,
            ..FeatureToggles::default()
        });
        let woke = tokio::time::timeout(TOGGLE_POLL * 2, waiter).await;
        assert!(matches!(woke, Ok(Ok(true))));
    }

    #[tokio::test]
    async fn wait_until_on_recorded_returns_false_on_shutdown_while_off() {
        let toggles = InForce::default();
        let shutdown = CancellationToken::new();
        shutdown.cancel();
        let record = WorkerRecord::detached(GATED);
        assert!(!wait_until_on_recorded(&toggles, |t| t.memory_keeper, &shutdown, &record).await);
        assert_eq!(record.last_skip().as_deref(), Some("toggle_off"));
    }
}
