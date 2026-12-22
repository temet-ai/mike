use crate::store::persistence::wright_repo::WrightPersist as _;
use std::path::PathBuf;

use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{bounded, counters, forks, logs};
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
        Probe::Logs => logs::check(&ctx.persist, Utc::now(), params).await,
        Probe::ColdForks => forks::check(pool, &check.name, params).await,
    }
}

pub(crate) async fn probe(check: &CheckRow, ctx: &WatchContext) -> CheckOutcome {
    match run_probe(check, ctx, &check.params).await {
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

async fn probe_subject(check: &CheckRow, ctx: &WatchContext, subject: &str) -> CheckOutcome {
    let mut params = check.params.clone();
    params[SUBJECTS] = json!([subject]);
    match run_probe(check, ctx, &params)
        .await
        .and_then(|findings| only_about(findings, subject))
    {
        Ok(findings) => CheckOutcome::Complete(findings),
        Err(reason) => CheckOutcome::Unknown(reason),
    }
}

#[cfg(any(test, feature = "test-seams"))]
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
    let outcome = match &scope.subject {
        Some(subject) => probe_subject(check, ctx, subject).await,
        None => probe(check, ctx).await,
    };
    let run = CheckRun {
        check: &check.name,
        source: &check.source,
        cadence: &check.cadence,
        started_at,
        outcome: &outcome,
        machine: ctx.machine,
    };
    let recorded = ctx
        .persist
        .wright()
        .record_wright_run_for(&run, scope)
        .await?;
    Ok((outcome, recorded))
}
