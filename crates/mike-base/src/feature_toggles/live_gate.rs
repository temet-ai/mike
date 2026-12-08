use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::FeatureToggles;
use crate::mike_state::InForce;

pub const TOGGLE_POLL: Duration = Duration::from_secs(2);

pub async fn wait_until_on(
    toggles: &InForce,
    on: impl Fn(&FeatureToggles) -> bool,
    shutdown: &CancellationToken,
) -> bool {
    loop {
        if on(&toggles.toggles()) {
            return true;
        }
        tokio::select! {
            biased;
            () = shutdown.cancelled() => return false,
            () = tokio::time::sleep(TOGGLE_POLL) => {}
        }
    }
}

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

    #[tokio::test]
    async fn wait_until_on_toggle_flipped_on_returns_true() {
        let toggles = InForce::new(
            FeatureToggles {
                memory_keeper: false,
                ..FeatureToggles::default()
            },
            crate::settings::SettingsOverlay::default(),
        );
        let shutdown = CancellationToken::new();
        let waiter = {
            let toggles = toggles.clone();
            let shutdown = shutdown.clone();
            tokio::spawn(
                async move { wait_until_on(&toggles, |t| t.memory_keeper, &shutdown).await },
            )
        };
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!waiter.is_finished());
        toggles.set_toggles(FeatureToggles {
            memory_keeper: true,
            ..FeatureToggles::default()
        });
        let woke = tokio::time::timeout(TOGGLE_POLL * 2, waiter).await;
        assert!(matches!(woke, Ok(Ok(true))));
    }

    #[tokio::test]
    async fn wait_until_on_shutdown_while_off_returns_false() {
        let toggles = InForce::default();
        let shutdown = CancellationToken::new();
        shutdown.cancel();
        assert!(!wait_until_on(&toggles, |t| t.memory_keeper, &shutdown).await);
    }
}
