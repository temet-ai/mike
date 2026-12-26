use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use super::ResponsesState;
use super::spool::{Manifest, lock, write_manifest};

pub(super) struct Schedule {
    started: Instant,
    running: AtomicBool,
    next_attempt: AtomicU64,
    failures: AtomicU32,
    reported: Mutex<HashSet<PathBuf>>,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            started: Instant::now(),
            running: AtomicBool::new(false),
            next_attempt: AtomicU64::new(0),
            failures: AtomicU32::new(0),
            reported: Mutex::default(),
        }
    }
}

impl Schedule {
    fn first_report_of(&self, staging: &Path) -> bool {
        self.reported
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(staging.to_path_buf())
    }
}

struct Running(Arc<Schedule>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::Release);
    }
}

pub(super) fn maybe_start(state: &ResponsesState) {
    let schedule = &state.recovery;
    let now = schedule.started.elapsed().as_secs();
    if now < schedule.next_attempt.load(Ordering::Acquire)
        || schedule.running.swap(true, Ordering::AcqRel)
    {
        return;
    }
    let running = Running(schedule.clone());
    let worker = state.clone();
    state.tasks.spawn(async move {
        let succeeded = recover_all(worker).await;
        let schedule = &running.0;
        let failures = if succeeded {
            schedule.failures.store(0, Ordering::Release);
            0
        } else {
            schedule
                .failures
                .fetch_add(1, Ordering::AcqRel)
                .saturating_add(1)
                .min(5)
        };
        let delay = 30_u64.saturating_mul(1_u64 << failures).min(600);
        schedule.next_attempt.store(
            schedule.started.elapsed().as_secs() + delay,
            Ordering::Release,
        );
    });
}

#[cfg(test)]
pub(super) async fn recover(state: ResponsesState) {
    let _ = recover_all(state).await;
}

async fn recover_all(state: ResponsesState) -> bool {
    let Some(persist) = &state.persist else {
        return true;
    };
    let Some(root) = state.capture_root.as_deref() else {
        return false;
    };
    match recover_directory(&state, persist, root).await {
        Ok(succeeded) => succeeded,
        Err(error) => {
            tracing::error!(error, "Codex capture staging scan failed");
            false
        }
    }
}

async fn recover_directory(
    state: &ResponsesState,
    persist: &crate::store::persistence::PersistHandle,
    root: &std::path::Path,
) -> Result<bool, String> {
    let mut entries = match tokio::fs::read_dir(root).await {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(true),
        Err(error) => return Err(error.to_string()),
    };
    let mut succeeded = true;
    while let Some(entry) = entries
        .next_entry()
        .await
        .map_err(|error| error.to_string())?
    {
        succeeded &= recover_entry(state, persist, entry).await;
    }
    Ok(succeeded)
}

async fn recover_entry(
    state: &ResponsesState,
    persist: &crate::store::persistence::PersistHandle,
    entry: tokio::fs::DirEntry,
) -> bool {
    if uuid::Uuid::parse_str(&entry.file_name().to_string_lossy()).is_err() {
        return true;
    }
    let path = entry.path();
    match recover_one(state, persist, &path).await {
        Ok(()) => true,
        Err(error) => {
            if state.recovery.first_report_of(&path) {
                tracing::error!(error, staging = %path.display(), "Codex capture recovery failed; files retained");
            }
            false
        }
    }
}

async fn recover_one(
    state: &ResponsesState,
    persist: &crate::store::persistence::PersistHandle,
    path: &std::path::Path,
) -> Result<(), String> {
    let Some(_lock) = lock(path).map_err(|error| error.to_string())? else {
        return Ok(());
    };
    let bytes = match tokio::fs::read(path.join("manifest.json")).await {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            match unfinished(path).await? {
                Some(bytes) => bytes,
                None => return Ok(()),
            }
        }
        Err(error) => return Err(error.to_string()),
    };
    let mut manifest: Manifest =
        serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    if manifest.exchange.status == "pending" {
        manifest.exchange.status = "aborted".into();
        manifest.exchange.metadata["error"] =
            serde_json::json!("capture recovered after the proxy stopped before finalization");
        manifest.response_complete = false;
        manifest.response_received |= tokio::fs::metadata(path.join("response"))
            .await
            .is_ok_and(|file| file.len() > 0);
        write_manifest(path, &manifest).await?;
    }
    recover_identity(state, persist, &mut manifest).await?;
    write_manifest(path, &manifest).await?;
    super::capture_write::persist(persist, path, &mut manifest).await?;
    super::record::finish_delivery(persist, &manifest)
        .await
        .map_err(|error| error.to_string())?;
    tokio::fs::remove_dir_all(path)
        .await
        .map_err(|error| error.to_string())
}

async fn unfinished(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let mut entries = tokio::fs::read_dir(path)
        .await
        .map_err(|error| error.to_string())?;
    let mut staged = Vec::new();
    while let Some(entry) = entries
        .next_entry()
        .await
        .map_err(|error| error.to_string())?
    {
        let name = entry.file_name().to_string_lossy().into_owned();
        let size = entry.metadata().await.map_err(|error| error.to_string())?;
        if name != "capture.lock" && name != "manifest.new" && size.len() > 0 {
            staged.push(name);
        }
    }
    if staged.is_empty() {
        return tokio::fs::remove_dir_all(path)
            .await
            .map(|()| None)
            .map_err(|error| error.to_string());
    }
    let written = tokio::fs::read(path.join("manifest.new"))
        .await
        .unwrap_or_default();
    if serde_json::from_slice::<Manifest>(&written).is_ok() {
        return Ok(Some(written));
    }
    Err(format!(
        "no manifest.json, but {} is staged",
        staged.join(", ")
    ))
}

async fn recover_identity(
    state: &ResponsesState,
    persist: &crate::store::persistence::PersistHandle,
    manifest: &mut Manifest,
) -> Result<(), String> {
    if manifest.exchange.session_uuid.is_some() {
        super::record::register_notification_target(
            persist,
            &manifest.identity,
            manifest.exchange.session_uuid,
        )
        .await;
        return Ok(());
    }
    let Some(identity) =
        super::wire_observation::resolve_source(persist, &manifest.identity).await?
    else {
        return Ok(());
    };
    manifest.exchange.session_uuid = Some(identity.session_id);
    manifest.identity.home = identity.codex_home;
    manifest.exchange.metadata["correlation"]["normalized_session"] =
        serde_json::json!({"source":"recovered_proxy_identity", "session_id":identity.session_id});
    let correlation = super::Correlation {
        session_uuid: Some(identity.session_id),
        cwd: identity.cwd,
        ..Default::default()
    };
    if !super::record::renew_held_registration(persist, identity.session_id).await {
        let launcher_pid = manifest.identity.launcher_pid;
        super::record::register_session(state, persist, &correlation, launcher_pid).await;
    }
    super::record::register_notification_target(
        persist,
        &manifest.identity,
        Some(identity.session_id),
    )
    .await;
    Ok(())
}
