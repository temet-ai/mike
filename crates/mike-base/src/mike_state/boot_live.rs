use std::sync::OnceLock;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::{InForce, boot, feed, listener};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::state::BootLive;

pub const RETRY_EVERY: Duration = Duration::from_secs(60);

static EXPECTED: OnceLock<Vec<String>> = OnceLock::new();

pub fn set_expected_workers(names: Vec<String>) {
    let _already = EXPECTED.set(names);
}

pub fn expected_workers() -> Option<Vec<String>> {
    EXPECTED.get().cloned()
}

pub fn live_now(in_force: &InForce) -> BootLive {
    let settings = in_force.load();
    let listener = listener::current();
    let feed = feed::current();
    BootLive {
        known_roles: Some(
            crate::worker_roles::names()
                .into_iter()
                .map(str::to_owned)
                .collect(),
        ),
        expected_workers: expected_workers(),
        settings_version: settings.version,
        settings_loaded_at: settings.loaded_at,
        restart_pending: settings.version.map(|_| settings.restart_pending()),
        listener: listener.map(|fact| fact.state.as_str().to_owned()),
        listener_since: listener.map(|fact| fact.since),
        last_notice_at: listener.and_then(|fact| fact.last_notice_at),
        feed: feed.map(|fact| fact.state.as_str().to_owned()),
        feed_since: feed.map(|fact| fact.since),
    }
}

pub async fn run(persist: PersistHandle, in_force: InForce, shutdown: CancellationToken) {
    let Some(boot_id) = boot_or_stop(&shutdown).await else {
        return;
    };
    let mut settings = in_force.subscribe();
    let mut listener_seen = listener::subscribe();
    let mut feed_seen = feed::subscribe();
    let mut written: Option<BootLive> = None;
    loop {
        write_if_changed(&persist, boot_id, &in_force, &mut written).await;
        tokio::select! {
            biased;
            () = shutdown.cancelled() => return,
            _ = settings.changed() => {}
            _ = listener_seen.changed() => {}
            _ = feed_seen.changed() => {}
            () = tokio::time::sleep(RETRY_EVERY) => {}
        }
    }
}

async fn boot_or_stop(shutdown: &CancellationToken) -> Option<i64> {
    let mut boot_seen = boot::subscribe_boot();
    tokio::select! {
        () = shutdown.cancelled() => None,
        found = boot_seen.wait_for(Option::is_some) => found.ok().and_then(|boot| *boot),
    }
}

async fn write_if_changed(
    persist: &PersistHandle,
    boot_id: i64,
    in_force: &InForce,
    written: &mut Option<BootLive>,
) {
    let live = live_now(in_force);
    if written.as_ref() == Some(&live) {
        return;
    }
    match persist.update_boot_live(boot_id, &live).await {
        Ok(()) => {
            *written = Some(live);
            super::cache::poke();
        }
        Err(error) => tracing::warn!(%error, "boot live facts not saved yet; retried"),
    }
}
