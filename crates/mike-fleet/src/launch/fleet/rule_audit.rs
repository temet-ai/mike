use crate::store::persistence::launch_repo::LaunchPersist as _;
use std::collections::HashSet;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::definition::FleetDefinition;
use crate::base_state::BaseState;
use crate::launch::{KillReport, ServerOpenRequest};
use crate::store::persistence::fleet::FleetRow;
use crate::store::persistence::launch::{LaunchListFilter, LaunchRow, NewRun};
use crate::store::persistence::{PersistError, PersistHandle, SessionSummaryRow};

pub const RUN_PREFIX: &str = "rule-audit-";
pub const IDLE_MINUTES: i64 = 5;
const AGENT: &str = "fleet-rule-auditor";
const COMPLETE: &str = "complete";
const CLOSE_REASON: &str = "one-shot job finished its first turn and sat idle";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditLaunch {
    pub source_run: String,
    pub run_id: String,
    pub session: Uuid,
    pub folder: String,
    pub prompt: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OneShot {
    pub launch_id: i64,
    pub session: Uuid,
    pub folder: String,
    pub opened: bool,
    pub pid: Option<i32>,
    pub machine: Option<Uuid>,
    pub has_brief: bool,
    pub last_status: Option<String>,
    pub last_seen: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holder {
    ThisMachine,
    AnotherMachine,
    Unknown,
}

impl OneShot {
    fn holder(&self, host: Option<Uuid>) -> Holder {
        match (self.machine, host) {
            (Some(machine), Some(host)) if machine == host => Holder::ThisMachine,
            (Some(_), Some(_)) => Holder::AnotherMachine,
            _ => Holder::Unknown,
        }
    }
}

#[async_trait::async_trait]
pub trait Effects: Send + Sync {
    async fn launch(&self, launch: &AuditLaunch) -> Result<(), String>;
    async fn kill(&self, session: Uuid) -> Result<KillReport, String>;
    fn process_present(&self, pid: i32) -> Option<bool>;
    async fn record_closed(&self, launch_id: i64, reason: &str) -> Result<(), String>;
}

#[async_trait::async_trait]
pub trait Ledger: Send + Sync {
    async fn already(&self, key: &str) -> bool;
    async fn mark(&self, key: &str);
}

pub fn told_key(source_run: &str) -> String {
    format!("rule-audit:{source_run}")
}

pub fn audit_run_id(source_run: &str) -> String {
    format!("{RUN_PREFIX}{source_run}")
}

pub fn prompt(source_run: &str, session: Uuid) -> String {
    format!(
        "Fleet run {source_run} has closed. Audit it. Your brief's run id is {source_run}; your session is {session}. Follow the 'After a run' section of your agent file, then end your turn."
    )
}

pub fn is_idle(shot: &OneShot, now: DateTime<Utc>) -> bool {
    let finished = shot
        .last_status
        .as_deref()
        .is_some_and(|status| status.eq_ignore_ascii_case(COMPLETE));
    let quiet = shot
        .last_seen
        .is_some_and(|seen| now - seen >= Duration::minutes(IDLE_MINUTES));
    shot.opened && shot.has_brief && finished && quiet
}

pub async fn start_after_close(
    effects: &dyn Effects,
    ledger: &dyn Ledger,
    folder: &str,
    source_run: &str,
) -> bool {
    let key = told_key(source_run);
    if ledger.already(&key).await {
        return false;
    }
    let session = Uuid::new_v4();
    let launch = AuditLaunch {
        source_run: source_run.to_string(),
        run_id: audit_run_id(source_run),
        session,
        folder: folder.to_string(),
        prompt: prompt(source_run, session),
    };
    match effects.launch(&launch).await {
        Ok(()) => {
            ledger.mark(&key).await;
            true
        }
        Err(err) => {
            tracing::warn!(run = source_run, error = %err, "fleet: the rule audit did not start; retrying next tick");
            false
        }
    }
}

pub fn worth_watching(
    shots: &[OneShot],
    host: Option<Uuid>,
    checkout_present: impl Fn(&str) -> bool,
) -> bool {
    shots.iter().any(|shot| match shot.holder(host) {
        Holder::ThisMachine => true,
        Holder::AnotherMachine => false,
        Holder::Unknown => checkout_present(&shot.folder),
    })
}

pub async fn close_idle(
    effects: &dyn Effects,
    shots: &[OneShot],
    host: Option<Uuid>,
    now: DateTime<Utc>,
    reported: &mut HashSet<i64>,
) -> Vec<i64> {
    let mut closed = Vec::new();
    let due = shots
        .iter()
        .filter(|shot| shot.holder(host) == Holder::ThisMachine && is_idle(shot, now));
    for shot in due {
        match close_one(effects, shot).await {
            Ok(()) => {
                reported.remove(&shot.launch_id);
                closed.push(shot.launch_id);
            }
            Err(problem) => log_still_open(shot, &problem, reported.insert(shot.launch_id)),
        }
    }
    closed
}

async fn close_one(effects: &dyn Effects, shot: &OneShot) -> Result<(), String> {
    let report = effects.kill(shot.session).await?;
    let present = shot.pid.and_then(|pid| effects.process_present(pid));
    if !process_ended(&report, present) {
        return Err(report.note.unwrap_or_else(|| {
            "its pane was closed, but its process was not seen to exit".to_string()
        }));
    }
    effects
        .record_closed(shot.launch_id, CLOSE_REASON)
        .await
        .map_err(|err| format!("its process has ended, but that could not be recorded: {err}"))
}

fn process_ended(report: &KillReport, recorded_pid_present: Option<bool>) -> bool {
    let no_surface_left = report.closed || report.surface.is_none();
    report.process_exited == Some(true) || (no_surface_left && recorded_pid_present == Some(false))
}

fn log_still_open(shot: &OneShot, problem: &str, first: bool) {
    if first {
        warn_still_open(shot, problem);
    } else {
        debug_still_open(shot, problem);
    }
}

fn warn_still_open(shot: &OneShot, problem: &str) {
    tracing::warn!(launch = shot.launch_id, session_id = %shot.session, %problem, "fleet: an idle one-shot launch is not closed yet; trying again each tick");
}

fn debug_still_open(shot: &OneShot, problem: &str) {
    tracing::debug!(launch = shot.launch_id, session_id = %shot.session, %problem, "fleet: an idle one-shot launch is still not closed");
}

struct Live<'a> {
    state: &'a BaseState,
    persist: &'a PersistHandle,
    run: &'a str,
}

#[async_trait::async_trait]
impl Effects for Live<'_> {
    async fn launch(&self, launch: &AuditLaunch) -> Result<(), String> {
        self.persist
            .launch()
            .upsert_run(&NewRun {
                run_id: launch.run_id.clone(),
                project_path: Some(launch.folder.clone()),
                backend: self.state.config().launch.backend.clone(),
                workspace_ref: None,
                tab_ref: None,
            })
            .await
            .map_err(|err| err.to_string())?;
        let request = ServerOpenRequest {
            folder: launch.folder.clone(),
            runtime: crate::runtime::RuntimeKind::Claude,
            claude_args: vec![
                "--session-id".to_string(),
                launch.session.to_string(),
                "--agent".to_string(),
                AGENT.to_string(),
                "--model".to_string(),
                "sonnet".to_string(),
            ],
            prompt: Some(launch.prompt.clone()),
            run: Some(launch.run_id.clone()),
            seat: Some("rule-audit".to_string()),
            session_name: Some(format!("rule-audit-{}", launch.source_run)),
            role: Some("rule-audit".to_string()),
            instructions: Some(
                "One-shot rule audit of a closed fleet run; end the turn when done.".to_string(),
            ),
            goal: Some(format!(
                "Audit the fleet text after run {}",
                launch.source_run
            )),
            template_id: None,
            worktree_ok: super::environment::repo_is_linked_worktree(&launch.folder).await,
            trust: false,
            proxy_env: true,
            remote_control: true,
            channels: true,
            backend: None,
            caller: Default::default(),
        };
        crate::launch::cli::open_unwatched(self.state.clone(), request)
            .await
            .map(|_| ())
            .map_err(|err| err.to_string())
    }

    async fn kill(&self, session: Uuid) -> Result<KillReport, String> {
        crate::launch::cli::server_ops::kill_unrecorded_for_server(self.state, session)
            .await
            .map_err(|err| err.to_string())
    }

    fn process_present(&self, pid: i32) -> Option<bool> {
        crate::launch::local_root::process_present(pid)
    }

    async fn record_closed(&self, launch_id: i64, reason: &str) -> Result<(), String> {
        self.persist
            .launch()
            .record_launch_closed(launch_id, reason, Some(true))
            .await
            .map_err(|err| err.to_string())
    }
}

#[async_trait::async_trait]
impl Ledger for Live<'_> {
    async fn already(&self, key: &str) -> bool {
        super::told::already(self.persist, self.run, key).await
    }

    async fn mark(&self, key: &str) {
        super::told::mark(self.persist, self.run, &[key.to_string()]).await;
    }
}

pub async fn start(
    state: &BaseState,
    persist: &PersistHandle,
    row: &FleetRow,
    def: &FleetDefinition,
    run_id: &str,
) {
    let live = Live {
        state,
        persist,
        run: run_id,
    };
    if start_after_close(&live, &live, &def.repo, run_id).await {
        tracing::info!(run = run_id, fleet = %row.slug, "fleet: started the rule audit for the closed run");
    }
}

fn shot_of(launch: &LaunchRow, summaries: &[SessionSummaryRow]) -> Option<OneShot> {
    let session = launch.session_uuid?;
    let id = session.to_string();
    let summary = summaries.iter().find(|summary| summary.session_id == id);
    Some(OneShot {
        launch_id: launch.id,
        session,
        folder: launch.folder.clone(),
        opened: launch.opened,
        pid: launch.pid,
        machine: summary.and_then(|summary| summary.machine_uuid),
        has_brief: launch.prompt_present || launch.brief_text.is_some(),
        last_status: summary.and_then(|summary| summary.last_status.clone()),
        last_seen: summary.map(|summary| summary.last_seen),
    })
}

fn log_launches_unread(err: &PersistError) {
    tracing::warn!(error = %err, "fleet: could not list open launches for the one-shot close");
}

fn log_sessions_unread(err: &PersistError) {
    tracing::warn!(error = %err, "fleet: could not read the sessions of the open one-shot launches");
}

async fn open_shots(persist: &PersistHandle) -> Option<Vec<OneShot>> {
    let launches = persist
        .launch()
        .list_launches(&LaunchListFilter {
            run_id: None,
            run_id_prefix: Some(RUN_PREFIX.to_owned()),
            open_only: true,
            backend: None,
            limit: i64::MAX,
        })
        .await
        .inspect_err(log_launches_unread)
        .ok()?;
    if launches.is_empty() {
        return Some(Vec::new());
    }
    let ids: Vec<Uuid> = launches.iter().filter_map(|l| l.session_uuid).collect();
    let summaries = persist
        .launch()
        .list_sessions_by_ids(&ids)
        .await
        .inspect_err(log_sessions_unread)
        .ok()?;
    let shots = launches
        .iter()
        .filter_map(|launch| shot_of(launch, &summaries))
        .collect();
    Some(shots)
}

pub async fn close_finished(
    state: &BaseState,
    persist: &PersistHandle,
    reported: &mut HashSet<i64>,
) -> bool {
    let Some(shots) = open_shots(persist).await else {
        return true;
    };
    let live = Live {
        state,
        persist,
        run: "",
    };
    let host = persist.host_machine();
    close_idle(&live, &shots, host, Utc::now(), reported).await;
    worth_watching(&shots, host, super::here::checkout_present)
}

#[cfg(test)]
#[path = "rule_audit_tests.rs"]
pub mod rule_audit_tests;
