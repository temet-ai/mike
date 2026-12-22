use std::io;
use std::path::Path;
use std::sync::Mutex;

use super::{CHECK_TIMEOUT, build_command_or_refusal, expand, run};
use crate::store::persistence::project_state::{CheckCommand, CheckSetter};
use crate::wright::repair::runner::{Cmd, CmdOutput, CommandRunner, Program};

const TEMPLATE: &str = "scripts/cx check --lib {packages}";

struct Recorder {
    code: i32,
    stdout: String,
    commands: Mutex<Vec<Cmd>>,
}

impl Recorder {
    fn exiting(code: i32, stdout: &str) -> Self {
        Self {
            code,
            stdout: stdout.to_owned(),
            commands: Mutex::new(Vec::new()),
        }
    }

    fn seen(&self) -> anyhow::Result<Vec<Cmd>> {
        let commands = self
            .commands
            .lock()
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .clone();
        Ok(commands)
    }
}

impl CommandRunner for Recorder {
    async fn run(&self, cmd: &Cmd) -> io::Result<CmdOutput> {
        self.commands
            .lock()
            .map_err(|e| io::Error::other(e.to_string()))?
            .push(cmd.clone());
        Ok(CmdOutput {
            code: Some(self.code),
            stdout: self.stdout.clone(),
            stderr: String::new(),
        })
    }
}

fn names(crates: &[&str]) -> Vec<String> {
    crates.iter().map(|name| (*name).to_owned()).collect()
}

fn command(text: &str) -> CheckCommand {
    CheckCommand {
        command: text.to_owned(),
        set_by: CheckSetter::Operator,
    }
}

#[tokio::test]
async fn check_with_project_template_runs_through_sh_and_never_cx() -> anyhow::Result<()> {
    let runner = Recorder::exiting(0, "");
    let worktree = Path::new("/work/tree");
    run(&runner, worktree, TEMPLATE, &names(&["mike-base"]))
        .await
        .map_err(|e| anyhow::anyhow!(e))?;
    let seen = runner.seen()?;
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!(seen[0].program, Program::Shell);
    assert_eq!(
        seen[0].args,
        vec!["-c", "scripts/cx check --lib -p mike-base"]
    );
    assert_eq!(seen[0].cwd, worktree);
    assert_eq!(seen[0].timeout, CHECK_TIMEOUT);
    assert_eq!(seen[0].line(), "sh -c scripts/cx check --lib -p mike-base");
    Ok(())
}

#[test]
fn expand_two_crates_repeats_the_package_flag() {
    assert_eq!(
        expand(TEMPLATE, &names(&["mike-base", "mike"])),
        "scripts/cx check --lib -p mike-base -p mike"
    );
}

#[test]
fn expand_crate_name_with_a_quote_is_shell_quoted() {
    assert_eq!(
        expand("cargo check {packages}", &names(&["a b", "it's"])),
        "cargo check -p 'a b' -p 'it'\\''s'"
    );
}

#[test]
fn expand_command_without_a_placeholder_is_unchanged() {
    assert_eq!(expand("make build", &names(&["mike-base"])), "make build");
}

#[tokio::test]
async fn check_with_no_crate_touched_runs_nothing() -> anyhow::Result<()> {
    let runner = Recorder::exiting(0, "");
    run(&runner, Path::new("/work/tree"), TEMPLATE, &[])
        .await
        .map_err(|e| anyhow::anyhow!(e))?;
    assert!(runner.seen()?.is_empty());
    Ok(())
}

#[tokio::test]
async fn check_whose_command_fails_reports_the_command_exit_and_output() -> anyhow::Result<()> {
    let runner = Recorder::exiting(101, "error[E0425]: cannot find value");
    let Err(reason) = run(
        &runner,
        Path::new("/work/tree"),
        TEMPLATE,
        &names(&["mike"]),
    )
    .await
    else {
        anyhow::bail!("a failing build must be an error");
    };
    assert!(
        reason.contains("sh -c scripts/cx check --lib -p mike")
            && reason.contains("exited Some(101)")
            && reason.contains("cannot find value"),
        "{reason}"
    );
    Ok(())
}

#[test]
fn build_command_absent_is_refused_with_the_named_reason() -> anyhow::Result<()> {
    let Err(refusal) = build_command_or_refusal(None) else {
        anyhow::bail!("a project without a build command must be refused");
    };
    assert_eq!(
        refusal.to_string(),
        "project has no build command; set it with mike project checks"
    );
    Ok(())
}

#[test]
fn build_command_blank_is_refused() {
    assert!(build_command_or_refusal(Some(&command("  "))).is_err());
}

#[test]
fn build_command_present_is_returned_as_set() -> anyhow::Result<()> {
    let found = build_command_or_refusal(Some(&command(TEMPLATE)))
        .map_err(|refusal| anyhow::anyhow!("{refusal}"))?;
    assert_eq!(found, TEMPLATE);
    Ok(())
}
