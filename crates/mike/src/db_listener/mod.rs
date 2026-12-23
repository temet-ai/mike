mod config_reload;

use std::time::Duration;

pub use config_reload::{CONFIG_CHANNEL, ConfigReloader, spawn_config_reloader};
use serde::Deserialize;
use sqlx::postgres::{PgListener, PgNotification};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use crate::mike_state::listener::{self as listener_state, ListenerState};
use crate::state::AppState;
use crate::store::models::{ProxyEvent, ResyncReason, RowChangedOp, RowChangedTable};
use crate::store::persistence::ActiveDbTarget;

const BACKOFF_INITIAL: Duration = Duration::from_millis(100);

const BACKOFF_MAX: Duration = Duration::from_secs(30);

#[derive(Debug, Deserialize)]
pub(crate) struct RowChangedPayload {
    pub table: RowChangedTable,
    pub id: String,
    #[serde(default)]
    pub session_id: Option<String>,
    pub op: RowChangedOp,
}

pub fn spawn_listener(state: &AppState) {
    let Some(persist) = state.persist.as_ref() else {
        return;
    };

    let url = match persist.active_target() {
        ActiveDbTarget::LocalFallback => state.config.local_database_url.clone(),
        ActiveDbTarget::Remote => state.config.database_url.clone(),
    };
    let Some(database_url) = url else {
        tracing::warn!(
            active_target = ?persist.active_target(),
            "db_listener: no URL for active persist target — skipping listener"
        );
        return;
    };

    let event_tx = state.event_tx.clone();
    let shutdown = state.shutdown.clone();
    let reloader = config_reload::spawn_config_reloader(state);
    state.tracker.spawn(async move {
        if let Err(err) = run(database_url, event_tx, reloader, shutdown).await {
            tracing::error!(
                error = %err,
                "db_listener task ended with an error; live config and cross-session updates are polled until mike restarts"
            );
        }
    });
}

pub async fn run(
    database_url: String,
    event_tx: broadcast::Sender<ProxyEvent>,
    reloader: ConfigReloader,
    shutdown: CancellationToken,
) -> anyhow::Result<()> {
    let outlets = Outlets {
        event_tx: &event_tx,
        reloader: &reloader,
    };
    let mut backoff: Duration = BACKOFF_INITIAL;
    let mut in_backoff: bool = false;
    let mut reason = ResyncReason::ListenerEstablishment;
    listener_state::set(ListenerState::Connecting);

    while let Some(listener) =
        establish_listener(&database_url, &mut backoff, &mut in_backoff, &shutdown).await
    {
        reset_backoff(&mut backoff, &mut in_backoff);
        tracing::info!("db_listener: LISTEN proxy.row_changed and {CONFIG_CHANNEL} established");
        announce_listening(outlets, reason);
        listen_until_lost(listener, outlets, &mut backoff, &mut in_backoff, &shutdown).await;
        reason = ResyncReason::Recovery;
    }
    Ok(())
}

async fn listen_until_lost(
    mut listener: PgListener,
    outlets: Outlets<'_>,
    backoff: &mut Duration,
    in_backoff: &mut bool,
    shutdown: &CancellationToken,
) {
    while !*in_backoff {
        let received = tokio::select! {
            biased;
            () = shutdown.cancelled() => {
                log_shutdown_signalled();
                return;
            }
            received = listener.try_recv() => received,
        };
        if handle_try_recv(received, outlets, backoff, in_backoff, shutdown).await {
            return;
        }
    }
}

#[derive(Clone, Copy)]
struct Outlets<'a> {
    event_tx: &'a broadcast::Sender<ProxyEvent>,
    reloader: &'a ConfigReloader,
}

fn route_notification(notification: &PgNotification, outlets: Outlets<'_>) {
    if notification.channel() == CONFIG_CHANNEL {
        outlets.reloader.request();
    } else {
        forward_notification(notification.payload(), outlets.event_tx);
    }
}

async fn handle_try_recv(
    recv_result: Result<Option<PgNotification>, sqlx::Error>,
    outlets: Outlets<'_>,
    backoff: &mut Duration,
    in_backoff: &mut bool,
    shutdown: &CancellationToken,
) -> bool {
    match recv_result {
        Ok(Some(notification)) => {
            listener_state::noticed();
            route_notification(&notification, outlets);
            false
        }
        Ok(None) => {
            tracing::warn!("db_listener: connection lost — reconnected and resubscribed");
            announce_listening(outlets, ResyncReason::Recovery);
            false
        }
        Err(e) => {
            listener_state::set(ListenerState::BackingOff);
            if back_off_after_recv_error(e, backoff, shutdown).await {
                return true;
            }
            *in_backoff = true;
            false
        }
    }
}

async fn establish_listener(
    database_url: &str,
    backoff: &mut Duration,
    in_backoff: &mut bool,
    shutdown: &CancellationToken,
) -> Option<PgListener> {
    loop {
        let connected = tokio::select! {
            biased;
            () = shutdown.cancelled() => {
                log_shutdown_during_backoff();
                return None;
            }
            connected = connect_and_listen(database_url) => connected,
        };
        match connected {
            Ok(listener) => return Some(listener),
            Err(err) => {
                listener_state::set(ListenerState::BackingOff);
                log_connect_error(&err, *backoff);
                if wait_and_double_backoff(backoff, shutdown).await {
                    log_shutdown_during_backoff();
                    return None;
                }
                *in_backoff = true;
            }
        }
    }
}

async fn connect_and_listen(database_url: &str) -> Result<PgListener, sqlx::Error> {
    let mut listener = PgListener::connect(database_url).await?;
    listener
        .listen_all(["proxy.row_changed", CONFIG_CHANNEL])
        .await?;
    Ok(listener)
}

fn announce_listening(outlets: Outlets<'_>, reason: ResyncReason) {
    listener_state::set(ListenerState::Connected);
    emit_resync_required(outlets.event_tx, reason);
    outlets.reloader.request();
}

fn emit_resync_required(event_tx: &broadcast::Sender<ProxyEvent>, reason: ResyncReason) {
    let _ = event_tx.send(ProxyEvent::ResyncRequired { reason });
}

fn reset_backoff(backoff: &mut Duration, in_backoff: &mut bool) {
    if *in_backoff {
        *backoff = BACKOFF_INITIAL;
        *in_backoff = false;
    }
}

fn log_shutdown_signalled() {
    tracing::debug!("db_listener: shutdown signalled, exiting");
}

async fn wait_and_double_backoff(backoff: &mut Duration, shutdown: &CancellationToken) -> bool {
    let exit = tokio::select! {
        biased;
        _ = shutdown.cancelled() => true,
        _ = tokio::time::sleep(*backoff) => false,
    };
    *backoff = (*backoff * 2).min(BACKOFF_MAX);
    exit
}

async fn back_off_after_recv_error(
    err: sqlx::Error,
    backoff: &mut Duration,
    shutdown: &CancellationToken,
) -> bool {
    log_recv_error(&err, *backoff);
    let exit = wait_and_double_backoff(backoff, shutdown).await;
    if exit {
        log_shutdown_during_backoff();
    }
    exit
}

fn log_recv_error(err: &sqlx::Error, backoff: Duration) {
    tracing::warn!(
        error = %err,
        backoff_ms = backoff.as_millis() as u64,
        "db_listener: PgListener::try_recv returned error; backing off before retry"
    );
}

fn log_connect_error(err: &sqlx::Error, backoff: Duration) {
    tracing::warn!(
        error = %err,
        backoff_ms = backoff.as_millis() as u64,
        "db_listener: connect/LISTEN failed; backing off before retry"
    );
}

fn log_shutdown_during_backoff() {
    tracing::debug!("db_listener: shutdown during back-off, exiting");
}

fn forward_notification(payload: &str, event_tx: &broadcast::Sender<ProxyEvent>) {
    let parsed: RowChangedPayload = match serde_json::from_str(payload) {
        Ok(p) => p,
        Err(err) => {
            tracing::warn!(
                error = %err,
                payload,
                "db_listener: failed to parse row_changed payload — skipping"
            );
            emit_resync_required(event_tx, ResyncReason::UnusableNotification);
            return;
        }
    };
    let event = ProxyEvent::RowChanged {
        table: parsed.table,
        id: parsed.id,
        session_id: parsed.session_id,
        op: parsed.op,
    };
    let _ = event_tx.send(event);
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) fn reconnected_for_tests(state: &AppState, reloader: &ConfigReloader) {
    let outlets = Outlets {
        event_tx: &state.event_tx,
        reloader,
    };
    announce_listening(outlets, ResyncReason::Recovery);
}
