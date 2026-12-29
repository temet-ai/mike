use crate::store::persistence::web_repo::WebPersist as _;
use std::path::Path;

use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use super::context::EngineerContext;
use super::conversation_file::{self, Purpose};
use super::home::RunDir;
use super::supervise::RunEnd;
use super::{RunMode, compare, finding, refusal};
use crate::llm::claude::account;
use crate::store::persistence::wright::{Accepted, AcceptedRun};

pub(super) const NOT_LIVE: &str =
    "the run's row was no longer live, so what it wrote was not stored";
const MAX_REFUSED_BYTES: usize = 16 * 1024;

pub(crate) struct Settled {
    pub(crate) output: Result<Value, String>,
    pub(crate) finding_id: Option<i64>,
}

impl Settled {
    fn refused(reason: String) -> Self {
        Self {
            output: Err(reason),
            finding_id: None,
        }
    }
}

fn read(out: &Path, mode: &RunMode, code: Option<i32>) -> Result<Vec<u8>, String> {
    let path = out.join(mode.output_file());
    std::fs::read(&path).map_err(|e| {
        let code = code.map_or("no exit code".to_owned(), |c| format!("exit code {c}"));
        format!(
            "the run ended with {code} and left no readable out/{}: {e}",
            mode.output_file()
        )
    })
}

fn json(bytes: &[u8], mode: &RunMode) -> Result<Value, String> {
    serde_json::from_slice(bytes).map_err(|e| {
        format!(
            "out/{} is not JSON at line {}, column {}: {e}",
            mode.output_file(),
            e.line(),
            e.column()
        )
    })
}

async fn end(ctx: &EngineerContext, id: i64, state: &str, code: Option<i32>, reason: Option<&str>) {
    if let Err(e) = ctx
        .persist
        .web()
        .end_wright_run(id, state, code, reason)
        .await
    {
        tracing::warn!(error = %e, investigation = id, "wright: the run's end could not be recorded; the next start reconciles it");
    }
}

fn kept_output(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut end = text.len().min(MAX_REFUSED_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].replace('\0', " ")
}

async fn refuse(
    ctx: &EngineerContext,
    run: &Ended<'_>,
    code: Option<i32>,
    reason: String,
    bytes: &[u8],
) -> Settled {
    let stored = ctx
        .persist
        .web()
        .refuse_wright_output(run.id, code, &reason, &kept_output(bytes))
        .await;
    if let Err(e) = stored {
        tracing::warn!(error = %e, investigation = run.id, "wright: the refused output could not be kept; the next start reconciles the run");
    }
    Settled::refused(reason)
}

async fn investigated(
    ctx: &EngineerContext,
    run: &Ended<'_>,
    code: Option<i32>,
    bytes: &[u8],
) -> Settled {
    let validated = match finding::validate(bytes, run.work) {
        Ok(validated) => validated,
        Err(reason) => return refuse(ctx, run, code, reason, bytes).await,
    };
    let accepted = ctx
        .persist
        .web()
        .accept_wright_finding(&AcceptedRun {
            run_id: run.id,
            exit_code: code,
            finding: &validated.finding,
            ruled_out: &json!(validated.ruled_out),
            questions: &validated.questions,
            answers: &validated.answers,
            followups: &validated.followups,
            root_cause: run.followup_id,
        })
        .await;
    match accepted {
        Ok(Some(accepted)) => {
            log_accepted(&accepted);
            let conversation = conversation_file::Finished {
                dir: run.dir,
                session: run.session,
                purpose: Purpose::of(run.followup_id),
                total_usd: refusal::total_usd(&run.dir.stdout),
            };
            conversation_file::keep(ctx, &conversation, accepted.finding_id).await;
            Settled {
                output: Ok(finding::as_json(&validated)),
                finding_id: Some(accepted.finding_id),
            }
        }
        Ok(None) => Settled::refused(NOT_LIVE.to_owned()),
        Err(e) => {
            let reason = format!("the finding could not be stored: {e}");
            refuse(ctx, run, code, reason, bytes).await
        }
    }
}

fn log_accepted(accepted: &Accepted) {
    if !accepted.ignored_answers.is_empty() {
        tracing::warn!(
            finding = accepted.finding_id,
            questions = ?accepted.ignored_answers,
            "wright: the finding answered questions that are not open for its cause; the answers were ignored"
        );
    }
}

async fn compared(
    ctx: &EngineerContext,
    run: &Ended<'_>,
    code: Option<i32>,
    bytes: &[u8],
) -> Settled {
    match compare::apply(ctx, run.id, code, bytes).await {
        Ok(output) => Settled {
            output: Ok(output),
            finding_id: None,
        },
        Err(reason) => {
            end(ctx, run.id, "failed", code, Some(&reason)).await;
            Settled::refused(reason)
        }
    }
}

pub(crate) struct Ended<'a> {
    pub(crate) id: i64,
    pub(crate) session: Uuid,
    pub(crate) mode: &'a RunMode,
    pub(crate) dir: &'a RunDir,
    pub(crate) work: &'a Path,
    pub(crate) followup_id: Option<i64>,
    pub(crate) resumed_usd: Option<f64>,
}

async fn record_cost(ctx: &EngineerContext, run: &Ended<'_>) {
    let Some(total) = refusal::total_usd(&run.dir.stdout) else {
        return;
    };
    let own = (total - run.resumed_usd.unwrap_or(0.0)).max(0.0);
    if let Err(e) = ctx.persist.web().record_wright_cost(run.id, own).await {
        tracing::warn!(error = %e, investigation = run.id, "wright: the run's cost could not be recorded");
    }
}

pub(crate) async fn settle(ctx: &EngineerContext, run: &Ended<'_>, outcome: &RunEnd) -> Settled {
    let settled = settle_output(ctx, run, outcome).await;
    conversation_file::discard(run.dir);
    record_cost(ctx, run).await;
    settled
}

fn note_refused_account(dir: &RunDir) {
    if let Some(refusal) = refusal::account_refusal(&dir.stdout) {
        account::tell(account::HOLD.refused(refusal, Utc::now()));
    }
}

async fn settle_output(ctx: &EngineerContext, run: &Ended<'_>, outcome: &RunEnd) -> Settled {
    let code = match outcome {
        RunEnd::Killed { reason } => {
            end(ctx, run.id, "killed", None, Some(reason)).await;
            return Settled::refused(reason.clone());
        }
        RunEnd::Exited { code } => *code,
    };
    note_refused_account(run.dir);
    let bytes = match read(&run.dir.output, run.mode, code) {
        Ok(bytes) => bytes,
        Err(reason) => {
            let (state, reason) = match refusal::api_refusal(&run.dir.stdout) {
                Some(refused) => ("unavailable", refused),
                None => ("failed", reason),
            };
            end(ctx, run.id, state, code, Some(&reason)).await;
            return Settled::refused(reason);
        }
    };
    match run.mode {
        RunMode::Investigate => return investigated(ctx, run, code, &bytes).await,
        RunMode::Compare => return compared(ctx, run, code, &bytes).await,
        RunMode::Repair { .. } | RunMode::Answer => {}
    }
    match json(&bytes, run.mode) {
        Ok(value) => {
            end(ctx, run.id, "finished", code, None).await;
            Settled {
                output: Ok(value),
                finding_id: None,
            }
        }
        Err(reason) => {
            end(ctx, run.id, "failed", code, Some(&reason)).await;
            Settled::refused(reason)
        }
    }
}
