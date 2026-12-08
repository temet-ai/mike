use crate::state::AppState;

#[cfg(test)]
#[path = "startup_sequence_tests.rs"]
mod startup_sequence_tests;

#[cfg(target_os = "macos")]
const PLATFORM_NOFILE_CEILING: u64 = 10_240;
#[cfg(not(target_os = "macos"))]
const PLATFORM_NOFILE_CEILING: u64 = 1_048_576;

pub(super) async fn run_startup_sequence(state: &AppState) -> Option<i64> {
    raise_open_file_limit();

    warn_on_non_loopback_binds(state);

    crate::startup::run_crash_recovery(state).await;

    crate::startup::record_build_identity(state).await;

    install_fleet_files();

    crate::startup::spawn_bundle_retry(state);

    crate::feature_presets::apply_pending_at_start(state).await;

    crate::startup::run_startup_session_sweep(state).await;

    crate::startup::run_client_stages_reload(state).await;

    let boot = super::state_boot::load(state).await;
    let boot_id = super::state_boot::record_boot(state, &boot).await;
    if let Some(boot_id) = boot_id {
        crate::mike_state::set_current_boot(boot_id);
    }
    super::state_boot::spawn_writer(state, &boot, boot_id);

    crate::startup::run_mailbox_reload(state).await;

    crate::startup::run_composable_session_warmup(state).await;

    crate::observability::banner::emit_startup_banner(state).await;

    state.spawn_change_feed();

    crate::db_listener::spawn_listener(state);

    boot_id
}

fn install_fleet_files() {
    let home = crate::launch::fleet::bundle::home();
    if let Err(problem) = crate::launch::fleet::bundle::install(&home) {
        warn_fleet_files_not_installed(&problem);
    }
}

fn warn_fleet_files_not_installed(problem: &str) {
    tracing::warn!(%problem, "mike could not install its fleet files at start");
}

fn warn_on_non_loopback_binds(state: &AppState) {
    let proxy_addr = &state.config().proxy_listen_addr;
    if !is_loopback_addr(proxy_addr) {
        warn_proxy_bind_non_loopback(proxy_addr);
    }
    let inspect_addr = &state.config().inspect_listen_addr;
    if !is_loopback_addr(inspect_addr) {
        warn_inspect_bind_non_loopback(inspect_addr);
    }
}

fn warn_proxy_bind_non_loopback(proxy_addr: &str) {
    tracing::warn!(
        proxy_listen_addr = %proxy_addr,
        "binding proxy to non-loopback address — Claude traffic will be network-accessible"
    );
}

fn warn_inspect_bind_non_loopback(inspect_addr: &str) {
    tracing::warn!(
        inspect_listen_addr = %inspect_addr,
        "binding inspect API to non-loopback address — inspection API will be network-accessible"
    );
}

fn is_loopback_addr(addr: &str) -> bool {
    addr.starts_with("127.") || addr.starts_with("localhost")
}

fn raise_open_file_limit() {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
    let limit = getrlimit(Resource::Nofile);
    let soft = limit.current.unwrap_or(u64::MAX);
    let hard = limit.maximum.unwrap_or(u64::MAX);
    let Some(target) = target_soft_nofile(soft, hard, PLATFORM_NOFILE_CEILING) else {
        info_open_file_limit_at_ceiling(soft, hard);
        return;
    };
    let raised = Rlimit {
        current: Some(target),
        maximum: limit.maximum,
    };
    match setrlimit(Resource::Nofile, raised) {
        Ok(()) => info_open_file_limit_raised(soft, target, hard),
        Err(error) => warn_open_file_limit_not_raised(soft, target, error),
    }
}

fn info_open_file_limit_raised(soft: u64, target: u64, hard: u64) {
    tracing::info!(from = soft, to = target, hard, "raised the open file limit");
}

fn warn_open_file_limit_not_raised(soft: u64, target: u64, error: rustix::io::Errno) {
    tracing::warn!(soft, target, %error, "mike could not raise its open file limit");
}

fn target_soft_nofile(soft: u64, hard: u64, ceiling: u64) -> Option<u64> {
    let target = hard.min(ceiling);
    (target > soft).then_some(target)
}

fn info_open_file_limit_at_ceiling(soft: u64, hard: u64) {
    tracing::info!(soft, hard, "open file limit already at its ceiling");
}
