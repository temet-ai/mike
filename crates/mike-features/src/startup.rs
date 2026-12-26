use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::mailbox::ReloadedMailboxRow;
use crate::store::persistence::{PersistError, PersistHandle};

fn should_record_build(config: &crate::config::ProxyConfig) -> bool {
    !config.smoke_run
}

pub async fn record_build_identity(state: &crate::state::AppState) {
    if !should_record_build(&state.config()) {
        log_smoke_run_skips_build();
        return;
    }
    let Some(persist) = state.persist() else {
        return;
    };
    let build = crate::change_log::current_build();
    let defaults = crate::change_log::code_defaults(&state.config());
    let recorded = crate::logged::ok_or_warn(
        persist.record_build_if_changed(build, defaults).await,
        "startup.record_build_identity",
    )
    .flatten();
    if let Some(id) = recorded {
        log_build_recorded(id, build.sha);
    }
}

fn log_smoke_run_skips_build() {
    tracing::info!("smoke-run: skipping build identity record");
}

fn log_build_recorded(change_id: i64, sha: &str) {
    tracing::info!(change_id, sha, "recorded new build on the change log");
}

pub fn spawn_bundle_retry(state: &crate::state::AppState) {
    if let Some(publisher) = state
        .steerer_service()
        .and_then(|service| service.bundle_publisher())
    {
        publisher.spawn_retry(&state.tracker, state.shutdown());
    }
}

pub async fn run_startup_session_sweep(state: &crate::state::AppState) {
    let cfg = state.config();
    if cfg.smoke_run {
        tracing::info!("smoke-run: skipping startup session sweep");
        return;
    }
    if !cfg.sweep_at_startup {
        return;
    }
    let Some(persist) = state.persist() else {
        return;
    };
    let default_ttl = crate::store::retention::RetentionPolicy::parse_duration(&cfg.default_ttl);
    let started = std::time::Instant::now();
    let result = persist
        .sweep_expired_sessions(default_ttl, chrono::Utc::now())
        .await;
    log_startup_session_sweep_result(result, default_ttl, started.elapsed());
}

fn log_startup_session_sweep_result(
    result: Result<u64, PersistError>,
    default_ttl: std::time::Duration,
    elapsed: std::time::Duration,
) {
    match result {
        Ok(removed) => log_startup_session_sweep_complete(removed, default_ttl, elapsed),
        Err(e) => log_startup_session_sweep_failed(&e),
    }
}

fn log_startup_session_sweep_complete(
    removed: u64,
    default_ttl: std::time::Duration,
    elapsed: std::time::Duration,
) {
    tracing::info!(
        sessions_removed = removed,
        default_ttl = ?default_ttl,
        elapsed_ms = elapsed.as_millis() as u64,
        "startup session sweep complete"
    );
}

fn log_startup_session_sweep_failed(e: &PersistError) {
    tracing::error!(
        error = %e,
        "startup session sweep failed — continuing boot"
    );
}

const CLIENT_STAGES_RELOAD_DAYS: i64 = 7;

pub async fn run_client_stages_reload(state: &crate::state::AppState) {
    let Some(persist) = state.persist() else {
        return;
    };
    let since = chrono::Utc::now() - chrono::Duration::days(CLIENT_STAGES_RELOAD_DAYS);
    match crate::client_stages::reload(persist, since).await {
        Ok(sessions) => log_client_stages_reloaded(sessions),
        Err(error) => log_client_stages_reload_failed(&error),
    }
}

fn log_client_stages_reloaded(sessions: usize) {
    tracing::info!(sessions, "client stages reloaded");
}

fn log_client_stages_reload_failed(error: &PersistError) {
    tracing::warn!(%error, "client stages: reload failed");
}

const MAILBOX_RELOAD_LIMIT: i64 = 256;

pub const CLAIMS_ARE_OLD_AFTER: std::time::Duration = std::time::Duration::from_secs(310);

pub async fn run_mailbox_reload(state: &crate::state::AppState) {
    if state.config().smoke_run {
        log_mailbox_reload_skipped_smoke_run();
        return;
    }
    let Some(persist) = state.persist() else {
        return;
    };

    release_unjudged_mail(state, persist, CLAIMS_ARE_OLD_AFTER).await;
    release_abandoned_mail_claims(persist).await;
    reload_once_claims_are_old(state, claims_in_flight(persist).await, CLAIMS_ARE_OLD_AFTER);
    let mut rows = fetch_all_unclaimed_mailbox_rows(persist, None).await;
    rows.extend(fetch_all_redelivery_mailbox_rows(persist).await);

    if rows.is_empty() {
        return;
    }

    let enqueued = rows.len();
    enqueue_reminders_for_reloaded_rows(state, &rows).await;
    log_mailbox_reload_enqueued(enqueued);
}

const FIRST_RELEASE_RETRY: std::time::Duration = std::time::Duration::from_secs(1);
const LONGEST_RELEASE_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

pub async fn release_unjudged_mail(
    state: &crate::state::AppState,
    persist: &PersistHandle,
    old_after: std::time::Duration,
) {
    let old_at = tokio::time::Instant::now() + old_after;
    let first_wait = match persist.launch().release_unjudged_holds().await {
        Ok(holds) => {
            log_holds_released(holds.released);
            if holds.too_young == 0 {
                return;
            }
            old_after
        }
        Err(error) => {
            log_holds_not_released(&error);
            FIRST_RELEASE_RETRY
        }
    };
    let (persist, shutdown) = (persist.clone(), state.shutdown());
    crate::observability::spans::spawn_tracked(&state.tracker, async move {
        tokio::select! {
            () = shutdown.cancelled() => {}
            () = release_until_old(&persist, old_at, first_wait) => {}
        }
    });
}

async fn release_until_old(
    persist: &PersistHandle,
    old_at: tokio::time::Instant,
    first_wait: std::time::Duration,
) {
    let (mut wait, mut retry) = (first_wait, FIRST_RELEASE_RETRY);
    loop {
        tokio::time::sleep(wait).await;
        let is_old = tokio::time::Instant::now() >= old_at;
        match persist.launch().release_unjudged_holds().await {
            Ok(holds) => {
                log_holds_released(holds.released);
                if is_old || holds.too_young == 0 {
                    return;
                }
                wait = old_at.saturating_duration_since(tokio::time::Instant::now());
            }
            Err(error) => {
                log_holds_not_released(&error);
                retry = (retry * 2).min(LONGEST_RELEASE_WAIT);
                wait = retry;
            }
        }
    }
}

fn log_holds_released(released: i64) {
    if released > 0 {
        tracing::warn!(
            released,
            "startup mailbox reload: released mail whose wake check never ended"
        );
    }
}

fn log_holds_not_released(error: &PersistError) {
    tracing::warn!(%error, "startup mailbox reload: could not release mail whose wake check never ended — trying again");
}

async fn claims_in_flight(persist: &PersistHandle) -> Vec<uuid::Uuid> {
    match persist.launch().fetch_claims_in_flight().await {
        Ok(messages) => messages,
        Err(e) => {
            tracing::warn!(
                error = %e,
                "startup mailbox reload: could not read the claims still in flight — continuing boot"
            );
            Vec::new()
        }
    }
}

pub fn reload_once_claims_are_old(
    state: &crate::state::AppState,
    in_flight: Vec<uuid::Uuid>,
    after: std::time::Duration,
) {
    if in_flight.is_empty() {
        return;
    }
    let state = state.clone();
    let tracker = state.tracker.clone();
    crate::observability::spans::spawn_tracked(&tracker, async move {
        let shutdown = state.shutdown();
        tokio::select! {
            () = shutdown.cancelled() => {}
            () = tokio::time::sleep(after) => reload_abandoned(&state, &in_flight).await,
        }
    });
}

async fn reload_abandoned(state: &crate::state::AppState, in_flight: &[uuid::Uuid]) {
    let Some(persist) = state.persist() else {
        return;
    };
    release_abandoned_mail_claims(persist).await;
    let rows = fetch_all_unclaimed_mailbox_rows(persist, Some(in_flight)).await;
    if rows.is_empty() {
        return;
    }
    let enqueued = rows.len();
    enqueue_reminders_for_reloaded_rows(state, &rows).await;
    log_mailbox_reload_enqueued(enqueued);
}

fn log_mailbox_reload_skipped_smoke_run() {
    tracing::info!("smoke-run: skipping mailbox reload");
}

fn log_mailbox_reload_enqueued(enqueued: usize) {
    tracing::info!(
        enqueued,
        "startup mailbox reload: re-enqueued pending cross-session messages"
    );
}

async fn fetch_all_unclaimed_mailbox_rows(
    persist: &PersistHandle,
    among: Option<&[uuid::Uuid]>,
) -> Vec<ReloadedMailboxRow> {
    match persist
        .launch()
        .fetch_all_pending_unclaimed(among, MAILBOX_RELOAD_LIMIT)
        .await
    {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!(
                error = %e,
                "startup mailbox reload: pending-unclaimed query failed — continuing boot"
            );
            Vec::new()
        }
    }
}

async fn release_abandoned_mail_claims(persist: &PersistHandle) {
    if let Err(e) = persist.launch().release_abandoned_claims().await {
        tracing::warn!(
            error = %e,
            "startup mailbox reload: could not release abandoned claims — the mailbox reaper tries again"
        );
    }
}

async fn fetch_all_redelivery_mailbox_rows(persist: &PersistHandle) -> Vec<ReloadedMailboxRow> {
    match persist
        .launch()
        .fetch_all_pending_redelivery(MAILBOX_RELOAD_LIMIT)
        .await
    {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!(
                error = %e,
                "startup mailbox reload: pending-redelivery query failed — continuing without it"
            );
            Vec::new()
        }
    }
}

async fn enqueue_reminders_for_reloaded_rows(
    state: &crate::state::AppState,
    rows: &[ReloadedMailboxRow],
) {
    let mut store = state.store.write().await;
    for entry in rows {
        let session_id = entry.row.to_session_uuid.to_string();
        if store.has_mailbox_reminder(&session_id, entry.row.message_uuid) {
            continue;
        }
        crate::injection::enqueue_if_admitted(
            &state.injection_gate,
            &mut store,
            &session_id,
            entry.row.to_reminder(),
        );
    }
}

pub async fn run_composable_session_warmup(state: &crate::state::AppState) {
    let Some(persist) = state.persist() else {
        return;
    };

    let rows = fetch_composable_session_seed_uuids(persist).await;
    if rows.is_empty() {
        return;
    }

    let seeded = rows.len();
    let mut store = state.store.write().await;
    for session_uuid in rows {
        store.seed_composable_session(&session_uuid.to_string());
    }
    drop(store);

    tracing::info!(
        seeded,
        "startup composable-session warmup: seeded composable_session_index from ledger"
    );
}

async fn fetch_composable_session_seed_uuids(persist: &PersistHandle) -> Vec<uuid::Uuid> {
    match sqlx::query_scalar(
        "SELECT DISTINCT s.session_uuid
         FROM system_prompts.session_prompts sp
         JOIN sessions.sessions s ON s.id = sp.session_id
         LEFT JOIN requests.requests r ON r.id = sp.request_id
         LEFT JOIN requests.turn_origins t ON t.id = r.turn_origin_id
         WHERE sp.lane = 'main'
           AND (sp.altered = true OR t.code = 'primary_first')",
    )
    .fetch_all(persist.pool())
    .await
    {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!(
                error = %e,
                "startup composable-session warmup: ledger query failed — continuing boot"
            );
            Vec::new()
        }
    }
}

pub async fn reload_mailbox_for_session(state: &crate::state::AppState, session_uuid: uuid::Uuid) {
    let Some(persist) = state.persist() else {
        return;
    };

    let mut rows = fetch_unclaimed_mailbox_rows_for(persist, session_uuid).await;
    rows.extend(fetch_redelivery_mailbox_rows_for(persist, session_uuid).await);

    if rows.is_empty() {
        return;
    }

    enqueue_reminders_for_reloaded_rows(state, &rows).await;
}

async fn fetch_unclaimed_mailbox_rows_for(
    persist: &PersistHandle,
    session_uuid: uuid::Uuid,
) -> Vec<ReloadedMailboxRow> {
    match persist
        .launch()
        .fetch_pending_unclaimed(session_uuid, MAILBOX_RELOAD_LIMIT)
        .await
    {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!(
                error = %e,
                session_id = %session_uuid,
                "first-seen mailbox reload: pending-unclaimed query failed"
            );
            Vec::new()
        }
    }
}

async fn fetch_redelivery_mailbox_rows_for(
    persist: &PersistHandle,
    session_uuid: uuid::Uuid,
) -> Vec<ReloadedMailboxRow> {
    match persist
        .launch()
        .fetch_pending_redelivery(session_uuid, MAILBOX_RELOAD_LIMIT)
        .await
    {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!(
                error = %e,
                session_id = %session_uuid,
                "first-seen mailbox reload: pending-redelivery query failed"
            );
            Vec::new()
        }
    }
}

#[cfg(test)]
pub mod build_identity_tests {
    use super::should_record_build;

    #[test]
    fn a_smoke_run_records_no_build() {
        let mut config = crate::config::ProxyConfig::for_tests_in_memory();
        assert!(should_record_build(&config));
        config.smoke_run = true;
        assert!(!should_record_build(&config));
    }
}
