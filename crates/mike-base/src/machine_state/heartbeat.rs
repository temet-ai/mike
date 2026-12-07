use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::HEARTBEAT_SECS;
use crate::store::persistence::PersistHandle;

pub async fn first_beat(persist: &PersistHandle, boot_id: i64) -> bool {
    match persist.beat(boot_id).await {
        Ok(()) => true,
        Err(error) => {
            warn_beat_failed(boot_id, &error);
            false
        }
    }
}

pub fn spawn_heartbeat(
    persist: PersistHandle,
    boot_id: i64,
    shutdown: CancellationToken,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(Duration::from_secs(HEARTBEAT_SECS));
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        ticks.tick().await;
        loop {
            tokio::select! {
                () = shutdown.cancelled() => return,
                _ = ticks.tick() => {}
            }
            if let Err(error) = persist.beat(boot_id).await {
                warn_beat_failed(boot_id, &error);
            }
        }
    })
}

fn warn_beat_failed(boot_id: i64, error: &impl std::fmt::Display) {
    tracing::warn!(boot_id, %error, "machine heartbeat could not be written");
}
