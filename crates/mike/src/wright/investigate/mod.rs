use crate::store::persistence::web_repo::WebPersist as _;
use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde_json::Value;
use tokio::process::Child;
use uuid::Uuid;

use crate::store::persistence::wright::{Inserted, NewInvestigation};

pub(crate) mod admission;
mod attended;
pub(crate) mod brief;
pub(crate) mod compare;
pub(crate) mod context;
pub(crate) mod conversation_file;
pub(crate) mod finding;
mod finish;
pub(crate) mod home;
mod launch;
pub(crate) mod login;
pub(crate) mod process;
pub(crate) mod reconcile;
pub(crate) mod refusal;
pub(crate) mod relay;
pub(crate) mod relay_inside;
pub(crate) mod request;
pub(crate) mod sandbox;
mod slot;
pub(crate) mod specialist;
pub(crate) mod supervise;
pub(crate) mod thread;
pub(crate) mod worker;

#[cfg(test)]
mod admission_tests;
#[cfg(test)]
mod brief_tests;
#[cfg(test)]
mod cause_fixture_tests;
#[cfg(test)]
mod cause_tests;
#[cfg(test)]
mod compare_tests;
#[cfg(test)]
mod context_tests;
#[cfg(test)]
mod conversation_tests;
#[cfg(test)]
mod finding_tests;
#[cfg(test)]
mod login_tests;
#[cfg(test)]
mod process_tests;
#[cfg(test)]
mod reconcile_tests;
#[cfg(test)]
mod relay_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod sandbox_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod thread_tests;

use attended::Attended;
pub(crate) use context::EngineerContext;
use conversation_file::Resume;
use home::RunDir;
use relay::RelayServer;
pub(crate) use supervise::RunEnd;
pub use worker::spawn_engineer_worker;

const READ_TOOLS: [&str; 4] = ["Read", "Glob", "Grep", "Bash"];
const REPAIR_TOOLS: [&str; 6] = ["Read", "Glob", "Grep", "Bash", "Edit", "Write"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RunMode {
    Investigate,
    Repair {
        worktree: PathBuf,
        agent: &'static str,
    },
    Answer,
    Compare,
}

impl RunMode {
    pub(crate) fn code(&self) -> &'static str {
        match self {
            RunMode::Investigate => "investigate",
            RunMode::Repair { .. } => "repair",
            RunMode::Answer => "answer",
            RunMode::Compare => "compare",
        }
    }

    pub(crate) fn from_code(code: &str) -> Option<RunMode> {
        match code {
            "investigate" => Some(RunMode::Investigate),
            "repair" => Some(RunMode::Repair {
                worktree: PathBuf::new(),
                agent: specialist::for_part(""),
            }),
            "answer" => Some(RunMode::Answer),
            "compare" => Some(RunMode::Compare),
            _ => None,
        }
    }

    pub(crate) fn output_file(&self) -> &'static str {
        match self {
            RunMode::Investigate => finding::FINDING_FILE,
            RunMode::Repair { .. } => "repair.json",
            RunMode::Answer => "answer.json",
            RunMode::Compare => compare::COMPARE_FILE,
        }
    }

    pub(crate) fn agent(&self) -> &'static str {
        match self {
            RunMode::Repair { agent, .. } => agent,
            RunMode::Investigate | RunMode::Answer | RunMode::Compare => {
                specialist::WRIGHT_ENGINEER
            }
        }
    }

    pub(crate) fn tools(&self) -> &'static [&'static str] {
        match self {
            RunMode::Repair { .. } => &REPAIR_TOOLS,
            RunMode::Investigate | RunMode::Answer | RunMode::Compare => &READ_TOOLS,
        }
    }

    pub(crate) fn keeps_conversation(&self) -> bool {
        matches!(self, RunMode::Investigate | RunMode::Compare)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RunRequest {
    pub mode: RunMode,
    pub problem_id: Option<i64>,
    pub followup_id: Option<i64>,
    pub brief: String,
    pub inputs: Vec<(String, Value)>,
    pub continues: Option<i64>,
    pub compares: Option<i64>,
    pub resume: Option<Resume>,
}

impl RunRequest {
    pub(crate) fn new(mode: RunMode, brief: String, inputs: Vec<(String, Value)>) -> Self {
        Self {
            mode,
            problem_id: None,
            followup_id: None,
            brief,
            inputs,
            continues: None,
            compares: None,
            resume: None,
        }
    }

    fn bytes(&self) -> i64 {
        let inputs: usize = self
            .inputs
            .iter()
            .filter_map(|(_, value)| serde_json::to_vec_pretty(value).ok())
            .map(|text| text.len())
            .sum();
        i64::try_from(self.brief.len() + inputs).unwrap_or(i64::MAX)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum StartRefused {
    #[error("the wright toggle is off")]
    Disabled,
    #[error("the machine is busy: {0}")]
    Overloaded(String),
    #[error("another engineer run is live")]
    Busy,
    #[error("{started} engineer runs started today; the daily limit is {limit}")]
    DailyLimit { started: i64, limit: i32 },
    #[error("the engineer is unavailable: {0}")]
    Unavailable(String),
    #[error("the Claude API refused the last run; no run starts before {until}")]
    Limited {
        until: chrono::DateTime<chrono::Utc>,
    },
    #[error("engineer run {investigation_id} could not start: {reason}")]
    Launch {
        investigation_id: i64,
        reason: String,
    },
}

impl StartRefused {
    pub(crate) fn passes(&self) -> bool {
        match self {
            Self::Disabled
            | Self::Overloaded(_)
            | Self::Busy
            | Self::DailyLimit { .. }
            | Self::Limited { .. } => true,
            Self::Unavailable(_) | Self::Launch { .. } => false,
        }
    }
}

pub(crate) struct RunHandle {
    pub(crate) investigation_id: i64,
    pub(crate) session_uuid: Uuid,
    pub(crate) deadline: DateTime<Utc>,
    req: RunRequest,
    dir: RunDir,
    work: PathBuf,
    child: Child,
    root: i32,
    relay: Option<RelayServer>,
    ctx: EngineerContext,
    _attended: Attended,
}

#[derive(Debug, Clone)]
pub(crate) struct RunOutcome {
    pub investigation_id: i64,
    pub session_uuid: Uuid,
    pub mode: RunMode,
    pub end: RunEnd,
    pub out_dir: PathBuf,
    pub output: Result<Value, String>,
    pub finding_id: Option<i64>,
}

fn unavailable(e: impl std::fmt::Display) -> StartRefused {
    StartRefused::Unavailable(e.to_string())
}

#[derive(Debug)]
struct Claimed {
    id: i64,
    deadline: DateTime<Utc>,
    attended: Attended,
}

async fn claim(
    ctx: &EngineerContext,
    req: &RunRequest,
    session: Uuid,
) -> Result<Claimed, StartRefused> {
    let attended = Attended::new(session);
    reconcile::reconcile(&ctx.persist, &ctx.machine)
        .await
        .map_err(unavailable)?;
    let row = NewInvestigation {
        mode: req.mode.code(),
        problem_id: req.problem_id,
        session_uuid: session,
        host: &ctx.machine.host,
        machine_uuid: ctx.machine.uuid,
        owner_pid: i32::try_from(std::process::id()).unwrap_or(i32::MAX),
        followup_id: req.followup_id,
        boot_id: crate::mike_state::current_boot(),
        input_bytes: req.bytes(),
        resumed_from: req.resume.as_ref().map(|resume| resume.finding_id),
        compares: req.compares,
    };
    match ctx.persist.web().insert_wright_run(&row).await {
        Ok(Inserted::Started {
            id, deadline_at, ..
        }) => Ok(Claimed {
            id,
            deadline: deadline_at,
            attended,
        }),
        Ok(Inserted::Busy) => Err(StartRefused::Busy),
        Ok(Inserted::DailyLimit { started, limit }) => {
            Err(StartRefused::DailyLimit { started, limit })
        }
        Err(e) => Err(unavailable(e)),
    }
}

pub(crate) async fn limited_until(ctx: &EngineerContext) -> Option<chrono::DateTime<chrono::Utc>> {
    match ctx.persist.web().wright_engineer_blocked_until().await {
        Ok(until) => until.filter(|until| *until > chrono::Utc::now()),
        Err(e) => {
            tracing::warn!(error = %e, "wright: the Claude limit could not be read; the run starts");
            None
        }
    }
}

pub(crate) async fn start_run(
    ctx: &EngineerContext,
    mut req: RunRequest,
) -> Result<RunHandle, StartRefused> {
    if !ctx.toggles.toggles().wright {
        return Err(StartRefused::Disabled);
    }
    if let Some(reason) = admission::machine_busy(&ctx.paths.locks()) {
        return Err(StartRefused::Overloaded(reason));
    }
    if let Some(until) = limited_until(ctx).await {
        return Err(StartRefused::Limited { until });
    }
    req.resume = conversation_file::choose(ctx, &req).await;
    let session = Uuid::new_v4();
    let Claimed {
        id,
        deadline,
        attended,
    } = claim(ctx, &req, session).await?;
    let dir = RunDir::new(&ctx.paths.runs, id);
    let start = launch::Start {
        id,
        session,
        deadline,
        dir: &dir,
    };
    match launch::launch(ctx, &req, &start).await {
        Ok(launched) => Ok(RunHandle {
            investigation_id: id,
            session_uuid: session,
            deadline,
            req,
            dir,
            work: launched.work,
            child: launched.child,
            root: launched.root,
            relay: Some(launched.relay),
            ctx: ctx.clone(),
            _attended: attended,
        }),
        Err(reason) => {
            dir.remove_home();
            conversation_file::discard(&dir);
            let _ = ctx
                .persist
                .web()
                .end_wright_run(id, "failed", None, Some(&reason))
                .await;
            Err(StartRefused::Launch {
                investigation_id: id,
                reason,
            })
        }
    }
}

async fn attend(handle: &mut RunHandle) -> RunEnd {
    let end = supervise::supervise(
        &handle.ctx,
        handle.investigation_id,
        &mut handle.child,
        handle.root,
        handle.deadline,
    )
    .await;
    if let Some(relay) = handle.relay.take() {
        relay.stop();
    }
    handle.dir.remove_home();
    end
}

async fn without_conversation(handle: &mut RunHandle, end: RunEnd) -> RunEnd {
    let wrote = handle.dir.output.join(handle.req.mode.output_file());
    if !matches!(end, RunEnd::Exited { .. }) || wrote.exists() {
        return end;
    }
    let Some(reason) = conversation_file::why_not_continued(&handle.dir) else {
        return end;
    };
    let Some(resume) = handle.req.resume.take() else {
        return end;
    };
    conversation_file::forget(&handle.ctx, handle.investigation_id, &resume, reason).await;
    let start = launch::Start {
        id: handle.investigation_id,
        session: handle.session_uuid,
        deadline: handle.deadline,
        dir: &handle.dir,
    };
    match launch::launch(&handle.ctx, &handle.req, &start).await {
        Ok(launched) => {
            handle.child = launched.child;
            handle.root = launched.root;
            handle.relay = Some(launched.relay);
            handle.work = launched.work;
            attend(handle).await
        }
        Err(e) => {
            handle.dir.remove_home();
            RunEnd::Killed {
                reason: format!("the run could not start again without the conversation: {e}"),
            }
        }
    }
}

pub(crate) async fn wait(mut handle: RunHandle) -> RunOutcome {
    let end = attend(&mut handle).await;
    let end = without_conversation(&mut handle, end).await;
    let ended = finish::Ended {
        id: handle.investigation_id,
        session: handle.session_uuid,
        mode: &handle.req.mode,
        dir: &handle.dir,
        work: &handle.work,
        followup_id: handle.req.followup_id,
        resumed_usd: handle
            .req
            .resume
            .as_ref()
            .and_then(|resume| resume.total_usd),
    };
    let settled = finish::settle(&handle.ctx, &ended, &end).await;
    RunOutcome {
        investigation_id: handle.investigation_id,
        session_uuid: handle.session_uuid,
        mode: handle.req.mode,
        end,
        out_dir: handle.dir.output,
        output: settled.output,
        finding_id: settled.finding_id,
    }
}
