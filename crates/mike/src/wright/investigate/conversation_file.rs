use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::{DateTime, Utc};
use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::RunRequest;
use super::context::EngineerContext;
use super::home::RunDir;
use super::sandbox::INSIDE_WORK;
use crate::store::persistence::web_repo::WebPersist as _;
use crate::store::persistence::wright::ProviderThread;
use crate::store::persistence::{PersistError, PersistHandle};

pub(crate) const KEPT_FOR: Duration = Duration::from_secs(55 * 60);
pub(crate) const MAX_CONTEXT_TOKENS: i64 = 120_000;
const NOT_FOUND: &str = "No conversation found";
const TOO_LONG: &str = "prompt is too long";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Purpose {
    Investigate,
    RootCause,
}

impl Purpose {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Purpose::Investigate => "investigate",
            Purpose::RootCause => "root_cause",
        }
    }

    pub(crate) fn of(followup_id: Option<i64>) -> Self {
        followup_id.map_or(Purpose::Investigate, |_| Purpose::RootCause)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Resume {
    pub(crate) finding_id: i64,
    pub(crate) session: Uuid,
    pub(crate) model: String,
    pub(crate) total_usd: Option<f64>,
    file: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Here {
    pub(crate) machine: Option<Uuid>,
    pub(crate) program: String,
    pub(crate) purpose: Option<Purpose>,
}

pub(crate) fn reason_to_start_again(
    kept: &ProviderThread,
    here: &Here,
    now: DateTime<Utc>,
) -> Option<&'static str> {
    let age = (now - kept.last_request_at).to_std().unwrap_or_default();
    let reasons = [
        (kept.drop_reason.is_some(), "dropped"),
        (Some(kept.machine_uuid) != here.machine, "other_machine"),
        (
            here.purpose
                .is_some_and(|purpose| purpose.code() != kept.purpose),
            "other_purpose",
        ),
        (kept.program != here.program, "other_claude"),
        (kept.cause_changed, "cause_changed"),
        (kept.context_tokens > MAX_CONTEXT_TOKENS, "too_long"),
        (age >= KEPT_FOR, "expired"),
    ];
    reasons
        .into_iter()
        .find_map(|(holds, reason)| holds.then_some(reason))
}

fn folder(runs: &Path) -> PathBuf {
    runs.parent().unwrap_or(runs).join("threads")
}

fn kept_file(runs: &Path, finding_id: i64) -> PathBuf {
    folder(runs).join(format!("{finding_id}.jsonl"))
}

pub(crate) fn program(ctx: &EngineerContext) -> String {
    ctx.paths.binaries.claude.display().to_string()
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

async fn kept(
    ctx: &EngineerContext,
    finding_id: i64,
    purpose: Option<Purpose>,
) -> Result<Resume, &'static str> {
    let row = ctx
        .persist
        .web()
        .wright_provider_thread(finding_id)
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, finding = finding_id, "wright: the kept conversation could not be read");
            "unreadable"
        })?
        .ok_or("none_kept")?;
    let here = Here {
        machine: ctx.machine.uuid,
        program: program(ctx),
        purpose,
    };
    if let Some(reason) = reason_to_start_again(&row, &here, Utc::now()) {
        return Err(reason);
    }
    let file = kept_file(&ctx.paths.runs, finding_id);
    let bytes = std::fs::read(&file).map_err(|_| "file_gone")?;
    if digest(&bytes) != row.sha256 {
        return Err("file_changed");
    }
    Ok(Resume {
        finding_id,
        session: row.session_uuid,
        model: row.model,
        total_usd: row.total_usd,
        file,
    })
}

pub(crate) async fn choose(ctx: &EngineerContext, req: &RunRequest) -> Option<Resume> {
    let (finding_id, purpose) = match (req.compares, req.continues) {
        (Some(finding_id), _) => (finding_id, None),
        (None, Some(finding_id)) => (finding_id, Some(Purpose::of(req.followup_id))),
        (None, None) => return None,
    };
    match kept(ctx, finding_id, purpose).await {
        Ok(resume) => Some(resume),
        Err(reason) => {
            log_starts_again(finding_id, reason);
            None
        }
    }
}

fn log_starts_again(finding: i64, reason: &str) {
    tracing::info!(
        finding,
        reason,
        "wright: the run starts from the saved record, not from the earlier conversation"
    );
}

fn file_of(projects: &Path, session: Uuid) -> PathBuf {
    projects
        .join(INSIDE_WORK.replace('/', "-"))
        .join(format!("{session}.jsonl"))
}

fn private(path: &Path, mode: u32) -> Result<(), String> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|e| format!("cannot restrict {}: {e}", path.display()))
}

pub(crate) fn place(dir: &RunDir, resume: Option<&Resume>) -> Result<(), String> {
    discard(dir);
    std::fs::create_dir_all(&dir.projects)
        .map_err(|e| format!("cannot create {}: {e}", dir.projects.display()))?;
    private(&dir.projects, 0o700)?;
    let Some(resume) = resume else {
        return Ok(());
    };
    let copy = file_of(&dir.projects, resume.session);
    if let Some(parent) = copy.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    std::fs::copy(&resume.file, &copy)
        .map_err(|e| format!("cannot copy the earlier conversation: {e}"))?;
    private(&copy, 0o600)
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LastRequest {
    pub(crate) model: String,
    pub(crate) context_tokens: i64,
    pub(crate) at: DateTime<Utc>,
}

pub(crate) fn last_request(text: &str) -> Option<LastRequest> {
    text.lines().rev().find_map(|line| {
        let row: Value = serde_json::from_str(line).ok()?;
        let usage = row["message"]["usage"].as_object()?;
        let last_pass = usage
            .get("iterations")
            .and_then(Value::as_array)
            .and_then(|passes| passes.iter().rfind(|pass| pass["type"] == "message"))
            .and_then(Value::as_object)
            .unwrap_or(usage);
        let count = |key: &str| last_pass.get(key).and_then(Value::as_i64).unwrap_or(0);
        Some(LastRequest {
            model: row["message"]["model"].as_str()?.to_owned(),
            context_tokens: count("input_tokens")
                + count("cache_read_input_tokens")
                + count("cache_creation_input_tokens")
                + count("output_tokens"),
            at: row["timestamp"].as_str()?.parse().ok()?,
        })
    })
}

pub(crate) struct Finished<'a> {
    pub(crate) dir: &'a RunDir,
    pub(crate) session: Uuid,
    pub(crate) purpose: Purpose,
    pub(crate) total_usd: Option<f64>,
}

pub(crate) async fn keep(ctx: &EngineerContext, run: &Finished<'_>, finding_id: i64) {
    let Some(machine) = ctx.machine.uuid else {
        return;
    };
    let kept = match moved(ctx, run, finding_id, machine) {
        Ok(kept) => kept,
        Err(reason) => return log_not_kept(finding_id, &reason),
    };
    if let Err(e) = ctx.persist.web().keep_wright_provider_thread(&kept).await {
        let _ = std::fs::remove_file(kept_file(&ctx.paths.runs, finding_id));
        log_not_kept(finding_id, &e.to_string());
    }
}

fn log_not_kept(finding: i64, reason: &str) {
    tracing::warn!(
        finding,
        reason,
        "wright: the conversation of an accepted finding was not kept; the next run starts from the record"
    );
}

fn moved(
    ctx: &EngineerContext,
    run: &Finished<'_>,
    finding_id: i64,
    machine: Uuid,
) -> Result<ProviderThread, String> {
    let from = file_of(&run.dir.projects, run.session);
    let bytes = std::fs::read(&from).map_err(|e| format!("cannot read {}: {e}", from.display()))?;
    let last =
        last_request(&String::from_utf8_lossy(&bytes)).ok_or("the conversation holds no answer")?;
    let folder = folder(&ctx.paths.runs);
    std::fs::create_dir_all(&folder)
        .map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
    private(&folder, 0o700)?;
    let to = kept_file(&ctx.paths.runs, finding_id);
    std::fs::rename(&from, &to).map_err(|e| format!("cannot move the conversation: {e}"))?;
    private(&to, 0o600)?;
    Ok(ProviderThread {
        finding_id,
        purpose: run.purpose.code().to_owned(),
        machine_uuid: machine,
        session_uuid: run.session,
        program: program(ctx),
        model: last.model,
        context_tokens: last.context_tokens,
        total_usd: run.total_usd,
        sha256: digest(&bytes),
        last_request_at: last.at,
        drop_reason: None,
        cause_changed: false,
    })
}

pub(crate) fn discard(dir: &RunDir) {
    if let Err(e) = std::fs::remove_dir_all(&dir.projects)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(error = %e, folder = %dir.projects.display(), "wright: a run's conversation could not be deleted");
    }
}

pub(crate) fn why_not_continued(dir: &RunDir) -> Option<&'static str> {
    let not_found = [&dir.stderr, &dir.stdout]
        .into_iter()
        .any(|path| std::fs::read_to_string(path).is_ok_and(|text| text.contains(NOT_FOUND)));
    if not_found {
        return Some("not_found");
    }
    super::refusal::api_refusal(&dir.stdout)
        .is_some_and(|said| said.to_lowercase().contains(TOO_LONG))
        .then_some("too_long")
}

pub(crate) async fn forget(ctx: &EngineerContext, run_id: i64, resume: &Resume, reason: &str) {
    let _ = std::fs::remove_file(&resume.file);
    let web = ctx.persist.web();
    let dropped = web
        .drop_wright_provider_thread(resume.finding_id, reason)
        .await;
    let forgotten = web.forget_wright_resume(run_id).await;
    if let Err(e) = dropped.and(forgotten) {
        tracing::warn!(error = %e, finding = resume.finding_id, "wright: a lost conversation could not be recorded as lost");
    }
}

fn old(path: &Path, now: SystemTime) -> bool {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|at| now.duration_since(at).ok())
        .is_some_and(|age| age >= KEPT_FOR)
}

fn delete_old_files(folder: &Path) -> usize {
    let now = SystemTime::now();
    let expired = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| old(path, now));
    expired
        .filter(|path| match std::fs::remove_file(path) {
            Ok(()) => true,
            Err(e) => {
                log_not_deleted(path, &e);
                false
            }
        })
        .count()
}

fn log_not_deleted(path: &Path, error: &std::io::Error) {
    tracing::warn!(error = %error, file = %path.display(), "wright: an old conversation could not be deleted");
}

pub(crate) async fn delete_expired(persist: &PersistHandle, machine: Option<Uuid>, runs: &Path) {
    if delete_old_files(&folder(runs)) == 0 {
        return;
    }
    let Some(machine) = machine else {
        return;
    };
    let recorded = persist
        .web()
        .expire_wright_provider_threads(machine, KEPT_FOR.as_secs_f64())
        .await;
    if let Err(e) = recorded {
        log_not_expired(&e);
    }
}

fn log_not_expired(error: &PersistError) {
    tracing::warn!(error = %error, "wright: old conversations could not be recorded as deleted");
}

pub(crate) fn delete_left_over(runs: &Path) {
    let Ok(entries) = std::fs::read_dir(runs) else {
        return;
    };
    for run in entries.filter_map(Result::ok) {
        let projects = run.path().join(super::home::PROJECTS);
        if projects.is_dir() {
            let _ = std::fs::remove_dir_all(projects);
        }
    }
}
