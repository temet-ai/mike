use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use chrono::{TimeDelta, Utc};
use uuid::Uuid;

use crate::machine_identity::MachineIdentity;
use crate::state::AppState;
use crate::state_store::session::REPLAY_CAPACITY;
use crate::state_store::{queue, session_memos, worker_memos};
use crate::store::persistence::state::{BootRow, PgStateSink};
use crate::store::persistence::{ActiveDbTarget, PersistHandle};

pub(crate) const BOOT_LOAD_DEADLINE: Duration = Duration::from_secs(5);
const RECENT: TimeDelta = TimeDelta::hours(24);

static WRITER_STOP: OnceLock<tokio_util::sync::CancellationToken> = OnceLock::new();

#[derive(Debug, Clone, Default)]
pub(crate) struct BootLoad {
    pub open_links: serde_json::Value,
    pub load_ms: i32,
    pub machine: Option<MachineIdentity>,
}

pub(crate) async fn load(state: &AppState) -> BootLoad {
    session_memos().install_relevance(state.lesson_cache.load().relevance.clone());
    let Some(persist) = state.persist() else {
        return BootLoad::default();
    };
    session_memos().install_source(Arc::new(persist.clone()));
    crate::state_store::worker::install_worker_source(persist.clone());
    let machine = crate::machine_identity::load_default()
        .await
        .map_err(|error| warn_load("machine identity", &error))
        .ok();
    let started = Instant::now();
    let loading = load_rows(persist, machine.as_ref().map(|m| m.machine_uuid));
    if tokio::time::timeout(BOOT_LOAD_DEADLINE, loading)
        .await
        .is_err()
    {
        warn_deadline();
    }
    let load_ms = i32::try_from(started.elapsed().as_millis()).unwrap_or(i32::MAX);
    log_restored("boot load ms", usize::try_from(load_ms).unwrap_or_default());
    BootLoad {
        open_links: crate::llm::link_state::open_links(),
        load_ms,
        machine,
    }
}

async fn load_rows(persist: &PersistHandle, machine: Option<Uuid>) {
    let since = Utc::now() - RECENT;
    if let Some(machine) = machine {
        load_links(persist, machine).await;
    }
    report(
        "session memos",
        persist
            .load_boot_memos(since, i64::try_from(REPLAY_CAPACITY).unwrap_or(256))
            .await
            .map(|memos| {
                let sessions = memos.primed.len();
                session_memos().fill_boot(memos.rows, &memos.primed, memos.held);
                sessions
            }),
    );
    report(
        "worker memos",
        persist.load_worker_memos().await.map(|rows| {
            let count = rows.len();
            worker_memos().fill(
                rows.into_iter()
                    .map(|(key, value)| (key, crate::state_store::WorkerMemo(value))),
                true,
            );
            count
        }),
    );
    report(
        "held blocks",
        persist
            .recent_held_blocks(since)
            .await
            .map(crate::held_blocks::restore_many),
    );
}

async fn load_links(persist: &PersistHandle, machine: Uuid) {
    report(
        "llm links",
        persist
            .load_llm_links(machine)
            .await
            .map(crate::llm::link_state::restore),
    );
    report(
        "limiter windows",
        persist
            .load_limiter_windows(machine)
            .await
            .map(crate::llm::limiter::persist::restore),
    );
}

fn report<E: std::fmt::Display>(what: &str, loaded: Result<usize, E>) {
    match loaded {
        Ok(restored) => log_restored(what, restored),
        Err(error) => warn_load(what, &error),
    }
}

fn log_restored(what: &str, restored: usize) {
    tracing::info!(what, restored, "state boot load: restored");
}

fn warn_load(what: &str, error: &impl std::fmt::Display) {
    tracing::warn!(what, %error, "state boot load: could not read; these start empty and load on demand");
}

fn warn_deadline() {
    tracing::warn!(
        deadline_ms = BOOT_LOAD_DEADLINE.as_millis(),
        "state boot load did not finish in time; the rest is read on demand"
    );
}

pub(crate) async fn record_boot(state: &AppState, boot: &BootLoad) -> Option<i64> {
    let config = state.config();
    if config.smoke_run {
        return None;
    }
    let persist = state.persist()?;
    let machine = boot.machine.as_ref()?;
    let ensured = persist
        .ensure_machine(machine.machine_uuid, &machine.machine_name)
        .await;
    if let Err(error) = ensured {
        error_boot_not_recorded(&error);
        return None;
    }
    let row = boot_row(persist, &config, machine.machine_uuid, boot).await;
    persist
        .insert_boot(&row)
        .await
        .map_err(|error| error_boot_not_recorded(&error))
        .ok()
}

fn error_boot_not_recorded(error: &impl std::fmt::Display) {
    tracing::error!(%error, "could not record this boot");
}

async fn boot_row(
    persist: &PersistHandle,
    config: &crate::config::ProxyConfig,
    machine: Uuid,
    boot: &BootLoad,
) -> BootRow {
    let build = crate::change_log::current_build();
    let migration_version = crate::store::persistence::migrations::installed_migrator()
        .await
        .ok()
        .and_then(|migrator| migrator.iter().map(|m| m.version).max());
    BootRow {
        machine_uuid: machine,
        instance_id: config.instance_id.clone(),
        boot_generation: config
            .boot_generation
            .parse()
            .unwrap_or_else(|_| Uuid::new_v4()),
        build_version: env!("CARGO_PKG_VERSION").to_owned(),
        build_sha: build.sha.to_owned(),
        migration_version,
        db_tier: match persist.active_target() {
            ActiveDbTarget::Remote => "shared",
            ActiveDbTarget::LocalFallback => "local_fallback",
        },
        open_links: boot.open_links.clone(),
        boot_load_ms: boot.load_ms,
    }
}

pub(crate) fn spawn_writer(state: &AppState, boot: &BootLoad, boot_id: Option<i64>) {
    if state.config().smoke_run {
        return;
    }
    let (Some(persist), Some(machine)) = (state.persist().cloned(), boot.machine.as_ref()) else {
        return;
    };
    let queue = queue().clone();
    queue.set_accepting(true);
    let sink = Arc::new(PgStateSink {
        persist: persist.clone(),
        machine: machine.machine_uuid,
    });
    let cancel = WRITER_STOP
        .get_or_init(tokio_util::sync::CancellationToken::new)
        .clone();
    crate::observability::spans::spawn_tracked(&state.tracker(), async move {
        let unsaved = crate::state_store::writer::run(queue, sink, cancel).await;
        record_stop(&persist, boot_id, unsaved).await;
    });
}

pub(crate) fn stop_writer() {
    if let Some(stop) = WRITER_STOP.get() {
        stop.cancel();
    }
}

async fn record_stop(persist: &PersistHandle, boot_id: Option<i64>, unsaved: usize) {
    if unsaved > 0 {
        error_unsaved(unsaved);
    }
    let Some(boot_id) = boot_id else {
        return;
    };
    if let Err(error) = persist.record_boot_stop(boot_id, unsaved).await {
        error_stop_not_recorded(&error, unsaved);
    }
}

fn error_unsaved(unsaved: usize) {
    tracing::error!(unsaved, "state writes not saved at shutdown");
}

fn error_stop_not_recorded(error: &impl std::fmt::Display, unsaved: usize) {
    tracing::error!(%error, unsaved, "could not record this boot's stop");
}
