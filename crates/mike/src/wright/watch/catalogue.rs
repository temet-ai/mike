use crate::store::persistence::web_repo::WebPersist as _;
use std::path::PathBuf;

use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{bounded, counters, forks, logs, logs_pairs};
use crate::store::persistence::wright::{CheckRow, RecordedRun};
use crate::store::persistence::{PersistError, PersistHandle};
use crate::wright::definition::SUBJECTS;
use crate::wright::definition::parse_probe;
use crate::wright::{CheckOutcome, CheckRun, Finding, Probe, RunScope};

#[derive(Debug, Clone)]
pub(crate) struct WatchContext {
    pub(crate) persist: PersistHandle,
    pub(crate) log_dir: Option<PathBuf>,
    pub(crate) machine: Option<Uuid>,
    pub(crate) repo_root: Option<PathBuf>,
}

async fn run_probe(
    check: &CheckRow,
    ctx: &WatchContext,
    params: &Value,
    evaluation: Uuid,
) -> Result<Vec<Finding>, String> {
    let pool = ctx.persist.pool();
    match parse_probe(&check.probe)? {
        Probe::Sql => {
            let query = check
                .query
                .as_deref()
                .ok_or_else(|| format!("{}: a sql check has no query", check.name))?;
            if counters::reads_counters(&check.name) {
                counters::save(pool, &check.name, params).await?;
            }
            bounded::findings(pool, &check.name, query, params).await
        }
        Probe::Logs => logs::check(&ctx.persist, Utc::now(), params, evaluation).await,
        Probe::ColdForks => forks::check(pool, &check.name, params).await,
    }
}

pub(super) async fn probe(check: &CheckRow, ctx: &WatchContext, evaluation: Uuid) -> CheckOutcome {
    match run_probe(check, ctx, &check.params, evaluation).await {
        Ok(findings) => CheckOutcome::Complete(findings),
        Err(reason) => CheckOutcome::Unknown(reason),
    }
}

fn only_about(findings: Vec<Finding>, subject: &str) -> Result<Vec<Finding>, String> {
    let other = findings
        .iter()
        .find(|finding| finding.evidence["subject"] != subject);
    match other {
        Some(finding) => Err(format!(
            "asked about `{subject}`, the query answered about {}",
            finding.evidence["subject"]
        )),
        None => Ok(findings),
    }
}

async fn probe_subject(
    check: &CheckRow,
    ctx: &WatchContext,
    subject: &str,
    evaluation: Uuid,
) -> CheckOutcome {
    let mut params = check.params.clone();
    params[SUBJECTS] = json!([subject]);
    match run_probe(check, ctx, &params, evaluation)
        .await
        .and_then(|findings| only_about(findings, subject))
    {
        Ok(findings) => CheckOutcome::Complete(findings),
        Err(reason) => CheckOutcome::Unknown(reason),
    }
}

#[cfg(test)]
pub(crate) async fn run_check(
    check: &CheckRow,
    ctx: &WatchContext,
) -> Result<(CheckOutcome, RecordedRun), PersistError> {
    run_check_for(check, ctx, &RunScope::default()).await
}

pub(crate) async fn run_check_for(
    check: &CheckRow,
    ctx: &WatchContext,
    scope: &RunScope,
) -> Result<(CheckOutcome, RecordedRun), PersistError> {
    let started_at = Utc::now();
    let evaluation = Uuid::new_v4();
    let outcome = match &scope.subject {
        Some(subject) => probe_subject(check, ctx, subject, evaluation).await,
        None => probe(check, ctx, evaluation).await,
    };
    let run = CheckRun {
        check: &check.name,
        source: &check.source,
        cadence: &check.cadence,
        started_at,
        outcome: &outcome,
        machine: ctx.machine,
    };
    let recorded = ctx.persist.web().record_wright_run_for(&run, scope).await?;
    confirm_the_grouping(check, ctx, evaluation, recorded.run_id).await;
    Ok((outcome, recorded))
}

async fn confirm_the_grouping(check: &CheckRow, ctx: &WatchContext, evaluation: Uuid, run: i64) {
    if parse_probe(&check.probe) != Ok(Probe::Logs) {
        return;
    }
    if let Err(error) = logs_pairs::confirm_joined(&ctx.persist, evaluation, run).await {
        tracing::warn!(%error, run, "wright: the use of joined log groups was not recorded");
    }
}
