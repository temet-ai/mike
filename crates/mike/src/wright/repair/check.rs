use std::path::Path;
use std::time::Duration;

use super::RepairContext;
use super::feedback::tail_of;
use super::policy::ChangedFile;
use super::runner::{Cmd, CommandRunner, Program, output};
use crate::store::persistence::PersistError;
use crate::store::persistence::project_state::{CheckCommand, Selection};

#[cfg(test)]
#[path = "check_tests.rs"]
mod check_tests;

const CHECK_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const CHECK_TAIL: usize = 4000;
const NO_BUILD_COMMAND: &str = "project has no build command; set it with mike project checks";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RefusalReason(String);

impl RefusalReason {
    pub(crate) fn into_string(self) -> String {
        self.0
    }
}

impl std::fmt::Display for RefusalReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

pub(crate) fn build_command_or_refusal(
    build: Option<&CheckCommand>,
) -> Result<String, RefusalReason> {
    build
        .map(|check| check.command.trim())
        .filter(|command| !command.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| RefusalReason(NO_BUILD_COMMAND.to_owned()))
}

pub(super) async fn project_build_command<R, E, B>(
    ctx: &RepairContext<R, E, B>,
) -> Result<Result<String, RefusalReason>, PersistError> {
    let root = ctx.repo.root.to_string_lossy().into_owned();
    match ctx.persist.select_project(&root, ctx.machine).await {
        Ok(project) => Ok(build_command_or_refusal(project.checks.build.as_ref())),
        Err(Selection::Db(error)) => Err(error),
        Err(other) => Ok(Err(RefusalReason(format!(
            "no project for {root} ({other}): {NO_BUILD_COMMAND}"
        )))),
    }
}

fn quoted(name: &str) -> String {
    let plain = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b));
    if plain {
        return name.to_owned();
    }
    format!("'{}'", name.replace('\'', "'\\''"))
}

pub(crate) fn expand(command: &str, crates: &[String]) -> String {
    let packages: Vec<String> = crates
        .iter()
        .map(|name| format!("-p {}", quoted(name)))
        .collect();
    command.replace("{packages}", &packages.join(" "))
}

pub(crate) fn crates_of(files: &[ChangedFile]) -> Vec<String> {
    let mut crates: Vec<String> = files
        .iter()
        .filter(|file| file.path.ends_with(".rs") || file.path.ends_with("Cargo.toml"))
        .filter_map(|file| {
            let rest = file.path.strip_prefix("crates/")?;
            let (name, _) = rest.split_once('/')?;
            Some(name.to_owned())
        })
        .collect();
    crates.sort();
    crates.dedup();
    crates
}

pub(crate) async fn run<R: CommandRunner>(
    runner: &R,
    worktree: &Path,
    command: &str,
    crates: &[String],
) -> Result<(), String> {
    if crates.is_empty() {
        return Ok(());
    }
    let expanded = expand(command, crates);
    let cmd = Cmd::new(Program::Shell, worktree, &["-c", &expanded]).with_timeout(CHECK_TIMEOUT);
    let out = output(runner, &cmd).await.map_err(|e| e.to_string())?;
    if out.ok() {
        return Ok(());
    }
    Err(format!(
        "`{}` exited {:?}: {}",
        cmd.line(),
        out.code,
        tail_of(&out.combined(), CHECK_TAIL)
    ))
}
