use std::time::Duration;

use tokio::time::Instant;

use super::endpoints::Endpoints;
use super::error::ServiceError;
use super::manager::Manager;
use super::spec::ServiceKind;
use super::state::Activity;
use crate::db_provision::{Call, Captured, Runner};

pub(crate) const RETRY_PAUSE: Duration = Duration::from_millis(500);
pub(crate) const BOOTSTRAP_MARGIN: Duration = Duration::from_secs(20);

pub(crate) struct Context<'a, R: Runner> {
    pub(crate) runner: &'a R,
    pub(crate) manager: &'a Manager,
    pub(crate) endpoints: &'a Endpoints,
    pub(crate) listening: fn(&str) -> bool,
    pub(crate) pause: Duration,
    pub(crate) out: &'a dyn Fn(&str),
}

pub(crate) async fn run_loose<R: Runner>(
    runner: &R,
    call: &Call,
) -> Result<Captured, ServiceError> {
    runner
        .run(call)
        .await
        .map_err(|source| ServiceError::Spawn {
            program: call.program.clone(),
            source,
        })
}

pub(crate) async fn run_checked<R: Runner>(
    runner: &R,
    call: &Call,
) -> Result<Captured, ServiceError> {
    let captured = run_loose(runner, call).await?;
    if captured.success {
        Ok(captured)
    } else {
        Err(ServiceError::CommandFailed {
            command: call.shown(),
            detail: captured.detail(),
        })
    }
}

fn is_launchctl(call: &Call, verb: &str) -> bool {
    call.program == "launchctl" && call.args.first().is_some_and(|a| a == verb)
}

pub(crate) async fn run_step<R: Runner>(
    ctx: &Context<'_, R>,
    kind: ServiceKind,
    call: &Call,
) -> Result<(), ServiceError> {
    if is_launchctl(call, "bootout") {
        return stop_before_start(ctx, kind, call).await;
    }
    let started = Instant::now();
    let exit_seconds = ctx.manager.exit_seconds(kind);
    let waiting = |detail: &str| (ctx.out)(&waiting_line(kind, exit_seconds, detail));
    let result = run_retrying(ctx.runner, call, ctx.pause, exit_seconds, waiting).await;
    let Err(ServiceError::CommandFailed { command, detail }) = result else {
        return result;
    };
    let now = activity(ctx.runner, ctx.manager, kind).await?;
    if matches!(now, Activity::Running { .. } | Activity::Unknown(_)) {
        return Err(ServiceError::CommandFailed { command, detail });
    }
    Err(ServiceError::NotRunning {
        name: kind.name(),
        command,
        waited: started.elapsed().as_secs(),
        detail: first_line(&detail).to_string(),
    })
}

async fn stop_before_start<R: Runner>(
    ctx: &Context<'_, R>,
    kind: ServiceKind,
    call: &Call,
) -> Result<(), ServiceError> {
    let captured = run_loose(ctx.runner, call).await?;
    if !captured.success {
        (ctx.out)(&format!(
            "{}: `{}` reported: {}. Starting it all the same",
            kind.name(),
            call.shown(),
            first_line(&captured.detail())
        ));
    }
    Ok(())
}

fn bootstrap_limit(exit_seconds: u64) -> Duration {
    Duration::from_secs(exit_seconds) + BOOTSTRAP_MARGIN
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or(text)
}

fn waiting_line(kind: ServiceKind, exit_seconds: u64, detail: &str) -> String {
    format!(
        "{name}: launchd does not start it yet ({reason}). It refuses while an old process is still ending, and it gives that one {exit_seconds}s. Trying for up to {limit}s; let this command finish, or the {name} may stay stopped",
        name = kind.name(),
        reason = first_line(detail),
        limit = bootstrap_limit(exit_seconds).as_secs(),
    )
}

pub(crate) async fn run_retrying<R: Runner>(
    runner: &R,
    call: &Call,
    pause: Duration,
    exit_seconds: u64,
    waiting: impl Fn(&str),
) -> Result<(), ServiceError> {
    if is_launchctl(call, "bootout") {
        return run_loose(runner, call).await.map(|_| ());
    }
    match run_checked(runner, call).await {
        Err(ServiceError::CommandFailed { detail, .. }) if is_launchctl(call, "bootstrap") => {
            waiting(&detail);
        }
        first => return first.map(|_| ()),
    }
    let deadline = Instant::now() + bootstrap_limit(exit_seconds);
    loop {
        tokio::time::sleep(pause).await;
        let last = run_checked(runner, call).await;
        if last.is_ok() || Instant::now() >= deadline {
            return last.map(|_| ());
        }
    }
}

pub(crate) async fn activity<R: Runner>(
    runner: &R,
    manager: &Manager,
    kind: ServiceKind,
) -> Result<Activity, ServiceError> {
    let captured = run_loose(runner, &manager.state_call(kind)).await?;
    Ok(manager.parse_state(&captured))
}
