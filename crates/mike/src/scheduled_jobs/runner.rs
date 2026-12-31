use std::collections::VecDeque;
use std::io::Write;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};
use tokio::time::timeout;

use super::alarm::Alarm;
use super::by_hand::HandRun;
use super::control::Trigger;
use super::jobs::Job;

const DRAIN_GRACE: Duration = Duration::from_secs(2);
const TAIL_LINES: usize = 20;
pub(super) const JOB_RUN_VAR: &str = "MIKE_JOB_RUN";
const TRIGGER_VAR: &str = "MIKE_JOB_TRIGGER";
const LAUNCH: &str = r#"umask 077 && level="$1" && shift && exec nice -n "$level" "$@""#;
const DATABASE_URL_VAR: &str = "MIKE_DATABASE_URL";
pub(super) const SCHEMA_MISMATCH: &str = "database schema does not match this binary";

static DATABASE_URL: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub(super) fn share_database_url(url: String) {
    let _ = DATABASE_URL.set(url);
}

fn job_database_url() -> Option<&'static str> {
    if std::env::var_os(DATABASE_URL_VAR).is_some() {
        return None;
    }
    DATABASE_URL.get().map(String::as_str)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RunResult {
    Succeeded,
    Alarmed(i32),
    Exited(i32),
    Signalled,
    TimedOut(Duration),
    Unrunnable(String),
    SchemaMismatch(String),
}

impl RunResult {
    pub(crate) fn exit_code(&self) -> Option<i32> {
        match self {
            Self::Succeeded => Some(0),
            Self::Alarmed(code) | Self::Exited(code) => Some(*code),
            Self::Signalled | Self::TimedOut(_) | Self::Unrunnable(_) | Self::SchemaMismatch(_) => {
                None
            }
        }
    }

    pub(crate) fn completed(&self) -> bool {
        matches!(self, Self::Succeeded | Self::Alarmed(_))
    }

    pub(crate) fn waits_for_redeploy(&self) -> bool {
        matches!(self, Self::SchemaMismatch(_))
    }

    pub(crate) fn describe(&self) -> String {
        match self {
            Self::Succeeded => "succeeded".to_owned(),
            Self::Alarmed(code) => format!("finished and raised an alarm (exit code {code})"),
            Self::Exited(code) => format!("exited with code {code}"),
            Self::Signalled => "was ended by a signal".to_owned(),
            Self::TimedOut(limit) => {
                format!("ran past {} minutes and was stopped", limit.as_secs() / 60)
            }
            Self::Unrunnable(why) => format!("could not be run: {why}"),
            Self::SchemaMismatch(refusal) => format!(
                "did not run because this machine's mike binary and the database schema differ; redeploy this machine ({refusal})"
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RunReport {
    pub(super) result: RunResult,
    pub(super) duration: Duration,
    pub(super) tail: Vec<String>,
}

pub(super) enum StartedBy<'a> {
    Scheduler,
    Hand(&'a mut HandRun),
}

impl StartedBy<'_> {
    fn stdout(&self) -> Option<Box<dyn Write + Send>> {
        matches!(self, Self::Hand(_)).then(|| Box::new(std::io::stdout()) as Box<dyn Write + Send>)
    }

    fn stderr(&self) -> Option<Box<dyn Write + Send>> {
        matches!(self, Self::Hand(_)).then(|| Box::new(std::io::stderr()) as Box<dyn Write + Send>)
    }

    async fn wait(&mut self, child: &mut Child, limit: Duration) -> RunResult {
        match self {
            Self::Scheduler => wait_for(child, limit).await,
            Self::Hand(run) => run.wait(child).await,
        }
    }
}

pub(super) fn classify(status: ExitStatus) -> RunResult {
    match status.code() {
        Some(0) => RunResult::Succeeded,
        Some(code) => RunResult::Exited(code),
        None => RunResult::Signalled,
    }
}

fn alarm_or_failure(result: RunResult, alarm: Option<Alarm>) -> RunResult {
    match (result, alarm) {
        (RunResult::Exited(code), Some(alarm)) if alarm.covers(code) => RunResult::Alarmed(code),
        (other, _) => other,
    }
}

fn schema_mismatch(result: RunResult, tail: &[String]) -> RunResult {
    if !matches!(result, RunResult::Exited(_)) {
        return result;
    }
    match tail.iter().find(|line| line.contains(SCHEMA_MISMATCH)) {
        Some(line) => RunResult::SchemaMismatch(line.trim().to_owned()),
        None => result,
    }
}

async fn wait_for(child: &mut Child, limit: Duration) -> RunResult {
    match timeout(limit, child.wait()).await {
        Ok(Ok(status)) => classify(status),
        Ok(Err(e)) => RunResult::Unrunnable(format!("waiting for the script failed: {e}")),
        Err(_) => {
            if let Err(e) = child.kill().await {
                log_kill_failed(&e);
            }
            RunResult::TimedOut(limit)
        }
    }
}

fn log_kill_failed(e: &std::io::Error) {
    tracing::warn!(error = %e, "scheduled_jobs: could not stop the script after its time limit");
}

fn log_read_stopped(e: &std::io::Error) {
    tracing::debug!(error = %e, "scheduled_jobs: reading the script output stopped");
}

async fn collect<R: AsyncRead + Unpin>(
    reader: Option<R>,
    ring: &mut VecDeque<String>,
    kept: usize,
    mut passed_on: Option<Box<dyn Write + Send>>,
) {
    let Some(reader) = reader else {
        return;
    };
    let mut reader = BufReader::new(reader);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line).await {
            Ok(0) => return,
            Ok(_) => {
                if let Some(to) = &mut passed_on
                    && to.write_all(&line).and_then(|()| to.flush()).is_err()
                {
                    passed_on = None;
                }
                if ring.len() == kept {
                    ring.pop_front();
                }
                ring.push_back(String::from_utf8_lossy(&line).trim_end().to_owned());
            }
            Err(e) => {
                log_read_stopped(&e);
                return;
            }
        }
    }
}

fn last_lines(first: VecDeque<String>, second: VecDeque<String>) -> Vec<String> {
    let all: Vec<String> = first.into_iter().chain(second).collect();
    let skip = all.len().saturating_sub(TAIL_LINES);
    all.into_iter().skip(skip).collect()
}

fn alarm_lines(result: &RunResult, job: &Job, stdout: &VecDeque<String>) -> Option<Vec<String>> {
    match result {
        RunResult::Alarmed(_) => job.alarm?.lines(stdout),
        _ => None,
    }
}

fn unrunnable(why: String, started: Instant) -> RunReport {
    RunReport {
        result: RunResult::Unrunnable(why),
        duration: started.elapsed(),
        tail: Vec::new(),
    }
}

pub(super) fn script_dir_missing(root: &Path, job: &Job) -> bool {
    job.mike_command.is_none() && !root.join(job.script).parent().is_some_and(Path::is_dir)
}

pub(super) fn program(root: &Path, job: &Job) -> Result<Vec<std::ffi::OsString>, String> {
    let script = root.join(job.script);
    if script.is_file() {
        return Ok(vec![script.into_os_string()]);
    }
    let Some(subcommand) = job.mike_command else {
        return Err(format!("{} does not exist", script.display()));
    };
    let exe =
        std::env::current_exe().map_err(|e| format!("finding the mike binary failed: {e}"))?;
    Ok(std::iter::once(exe.into_os_string())
        .chain(subcommand.iter().map(std::ffi::OsString::from))
        .collect())
}

pub(super) async fn run_job(root: &Path, job: &Job, trigger: Trigger) -> RunReport {
    let program = match program(root, job) {
        Ok(program) => program,
        Err(why) => return unrunnable(why, Instant::now()),
    };
    let mut command = Command::new("sh");
    if let Some(url) = job_database_url() {
        command.env(DATABASE_URL_VAR, url);
    }
    command
        .env(TRIGGER_VAR, trigger.as_db())
        .arg("-c")
        .arg(LAUNCH)
        .arg("sh")
        .arg(job.nice.to_string())
        .args(&program)
        .args(job.args)
        .current_dir(root)
        .stdin(Stdio::null());
    run_program(command, job, StartedBy::Scheduler).await
}

pub(super) async fn run_program(
    mut command: Command,
    job: &Job,
    mut by: StartedBy<'_>,
) -> RunReport {
    let started = Instant::now();
    let spawned = command
        .env(JOB_RUN_VAR, job.name)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => return unrunnable(format!("starting it failed: {e}"), started),
    };
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdout_needed = job.alarm.and_then(Alarm::stdout_lines_needed);
    let mut out_ring = VecDeque::new();
    let mut err_ring = VecDeque::new();
    let (echo_out, echo_err) = (by.stdout(), by.stderr());
    let result = {
        let collecting = async {
            tokio::join!(
                collect(
                    stdout,
                    &mut out_ring,
                    stdout_needed.unwrap_or(TAIL_LINES),
                    echo_out
                ),
                collect(stderr, &mut err_ring, TAIL_LINES, echo_err)
            );
        };
        tokio::pin!(collecting);
        let waiting = by.wait(&mut child, job.timeout);
        tokio::pin!(waiting);
        tokio::select! {
            result = &mut waiting => {
                let _ = timeout(DRAIN_GRACE, &mut collecting).await;
                result
            }
            _ = &mut collecting => waiting.await,
        }
    };
    let result = alarm_or_failure(result, job.alarm);
    let tail =
        alarm_lines(&result, job, &out_ring).unwrap_or_else(|| last_lines(out_ring, err_ring));
    RunReport {
        result: schema_mismatch(result, &tail),
        duration: started.elapsed(),
        tail,
    }
}

#[cfg(test)]
#[path = "runner_tests.rs"]
mod tests;
