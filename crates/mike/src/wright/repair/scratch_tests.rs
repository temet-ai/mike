use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use serde_json::json;
use tempfile::TempDir;

use super::runner::{Cmd, CmdOutput, CommandRunner, ProcessRunner, Program};

pub(super) const BUGGY: &str = "add() { echo $(( $1 - $2 )); }\n";
pub(super) const FIXED: &str = "add() { echo $(( $1 + $2 )); }\n";
const CHECK: &str = ". ./src/calc.sh
[ \"$(add 2 3)\" = 5 ] || { echo 'FAIL src/calc.sh'; exit 1; }
for f in src/?.txt; do
  [ -e \"$f\" ] || continue
  grep -q BROKEN \"$f\" && { echo \"FAIL $f\"; exit 1; }
  grep -q SILENT \"$f\" && { echo 'the gate refused the branch'; exit 1; }
done
exit 0
";
const HOOK: &str = r#"#!/usr/bin/env bash
set -u
here=$(cd "$(dirname "$0")" && pwd)
status=0
while read -r _local sha _remote _remote_sha; do
  work="$here/work-$sha"
  rm -rf "$work" && mkdir -p "$work"
  git archive "$sha" | tar -x -C "$work"
  if (cd "$work" && sh scripts/check.sh); then
    echo "pass $sha" >>"$here/gate.log"
  else
    echo "fail $sha" >>"$here/gate.log"
    status=1
  fi
  rm -rf "$work"
done
exit "$status"
"#;
pub(super) const CHECK_NAME: &str = "request_failures";

pub(super) fn sh(dir: &Path, args: &[&str]) -> anyhow::Result<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()?;
    if !out.status.success() {
        anyhow::bail!(
            "git {} in {} failed: {}",
            args.join(" "),
            dir.display(),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

pub(super) fn write(path: &Path, text: &str) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, text)?;
    Ok(())
}

fn local_config(dir: &Path, hooks: &Path) -> anyhow::Result<()> {
    let hooks = hooks.display().to_string();
    for (key, value) in [
        ("user.name", "Scratch Peer"),
        ("user.email", "peer@scratch.invalid"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", hooks.as_str()),
    ] {
        sh(dir, &["config", key, value])?;
    }
    Ok(())
}

pub(super) struct Scratch {
    pub(super) _dir: TempDir,
    pub(super) remote: PathBuf,
    pub(super) root: PathBuf,
    pub(super) hooks: PathBuf,
    peer: PathBuf,
    merger: PathBuf,
}

impl Scratch {
    pub(super) fn create() -> anyhow::Result<Self> {
        let dir = tempfile::tempdir()?;
        let base = dir.path().to_path_buf();
        let (remote, root, hooks) = (
            base.join("remote.git"),
            base.join("main"),
            base.join("hooks"),
        );
        let empty = base.join("no-hooks");
        std::fs::create_dir_all(&empty)?;
        write(&hooks.join("pre-push"), HOOK)?;
        sh(
            &base,
            &["init", "--quiet", "--bare", "-b", "main", "remote.git"],
        )?;
        sh(&base, &["clone", "--quiet", "remote.git", "main"])?;
        local_config(&root, &hooks)?;
        Command::new("chmod")
            .arg("+x")
            .arg(hooks.join("pre-push"))
            .status()?;
        write(&root.join("src/calc.sh"), BUGGY)?;
        write(&root.join("scripts/check.sh"), CHECK)?;
        write(&root.join("README.md"), "scratch\n")?;
        sh(&root, &["add", "--all"])?;
        sh(
            &root,
            &["commit", "--quiet", "-m", "scratch: a replayable defect"],
        )?;
        let seed_hooks = format!("core.hooksPath={}", empty.display());
        sh(
            &root,
            &["-c", &seed_hooks, "push", "--quiet", "origin", "HEAD:main"],
        )?;
        for name in ["peer", "merger"] {
            sh(&base, &["clone", "--quiet", "remote.git", name])?;
            local_config(&base.join(name), &empty)?;
        }
        Ok(Self {
            peer: base.join("peer"),
            merger: base.join("merger"),
            _dir: dir,
            remote,
            root,
            hooks,
        })
    }

    pub(super) fn remote_main(&self) -> anyhow::Result<String> {
        sh(&self.remote, &["rev-parse", "refs/heads/main"])
    }

    pub(super) fn remote_branch(&self, branch: &str) -> Option<String> {
        sh(
            &self.remote,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("refs/heads/{branch}"),
            ],
        )
        .ok()
    }

    pub(super) fn on_main(&self, path: &str) -> anyhow::Result<String> {
        sh(&self.remote, &["show", &format!("main:{path}")])
    }

    pub(super) fn gate_log(&self) -> String {
        std::fs::read_to_string(self.hooks.join("gate.log")).unwrap_or_default()
    }

    pub(super) fn defect_replays(&self) -> anyhow::Result<bool> {
        let out = Command::new("sh")
            .arg("scripts/check.sh")
            .current_dir(&self.root)
            .output()?;
        Ok(!out.status.success())
    }

    pub(super) fn move_main(&self, file: &str) -> anyhow::Result<String> {
        sh(
            &self.peer,
            &["pull", "--quiet", "--ff-only", "origin", "main"],
        )?;
        write(&self.peer.join(file), "a peer landed this\n")?;
        sh(&self.peer, &["add", "--all"])?;
        sh(
            &self.peer,
            &["commit", "--quiet", "-m", "peer: unrelated change"],
        )?;
        sh(&self.peer, &["push", "--quiet", "origin", "HEAD:main"])?;
        self.remote_main()
    }

    fn squash(&self, branch: &str, title: &str) -> anyhow::Result<String> {
        sh(
            &self.merger,
            &[
                "fetch",
                "--quiet",
                "origin",
                "+refs/heads/*:refs/remotes/origin/*",
            ],
        )?;
        sh(&self.merger, &["reset", "--quiet", "--hard", "origin/main"])?;
        sh(
            &self.merger,
            &["merge", "--quiet", "--squash", &format!("origin/{branch}")],
        )?;
        sh(&self.merger, &["commit", "--quiet", "-m", title])?;
        sh(&self.merger, &["push", "--quiet", "origin", "HEAD:main"])?;
        sh(&self.merger, &["rev-parse", "HEAD"])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PrState {
    Open,
    Merged(String),
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Checks {
    Passed,
    Running,
    Failed,
    Never,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Github {
    pub(super) checks: Checks,
    pub(super) opened_minutes_ago: i64,
    pub(super) conflict: bool,
    pub(super) refuses_merge: bool,
}

impl Default for Github {
    fn default() -> Self {
        Self {
            checks: Checks::Passed,
            opened_minutes_ago: 40,
            conflict: false,
            refuses_merge: false,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Pr {
    pub(super) url: String,
    pub(super) branch: String,
    pub(super) state: PrState,
}

pub(super) struct ScratchGh {
    pub(super) scratch: Arc<Scratch>,
    pub(super) prs: Mutex<Vec<Pr>>,
    pub(super) commands: Mutex<Vec<Cmd>>,
    pub(super) github: Mutex<Github>,
    pub(super) move_main_on_create: Mutex<u32>,
    pub(super) cx_exit: Mutex<i32>,
    pub(super) perf_exits: Mutex<std::collections::VecDeque<i32>>,
}

fn arg_after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn reply(code: i32, stdout: String) -> io::Result<CmdOutput> {
    Ok(CmdOutput {
        code: Some(code),
        stdout,
        stderr: String::new(),
    })
}

fn other(e: anyhow::Error) -> io::Error {
    io::Error::other(e.to_string())
}

impl ScratchGh {
    pub(super) fn new(scratch: Arc<Scratch>) -> Self {
        Self {
            scratch,
            prs: Mutex::new(Vec::new()),
            commands: Mutex::new(Vec::new()),
            github: Mutex::new(Github::default()),
            move_main_on_create: Mutex::new(0),
            cx_exit: Mutex::new(0),
            perf_exits: Mutex::new(std::collections::VecDeque::new()),
        }
    }

    pub(super) fn perf_runs(&self) -> Vec<String> {
        self.programs()
            .into_iter()
            .filter(|line| line.starts_with("scripts/db-perf-check"))
            .collect()
    }

    fn perf(&self, cmd: &Cmd) -> io::Result<CmdOutput> {
        let code = self
            .perf_exits
            .lock()
            .ok()
            .and_then(|mut exits| exits.pop_front())
            .unwrap_or(0);
        let label = arg_after(&cmd.args, "--label").unwrap_or_default();
        let tier = arg_after(&cmd.args, "--tier").unwrap_or_default();
        let dir = cmd
            .cwd
            .join("scripts/db-code-graders/perf-evidence/2026-11-18");
        for (flag, kind) in [("--before", "before"), ("--after", "after")] {
            if let Some(source) = arg_after(&cmd.args, flag) {
                let text = std::fs::read_to_string(cmd.cwd.join(source))?;
                write(&dir.join(format!("{label}_{kind}.sql")), &text).map_err(other)?;
            }
        }
        let verdict = if code == 0 { "improved" } else { "regression" };
        let block = format!(
            "Perf-Tier: {tier}\nPerf-Label: {label}\nPerf-After-ms: 1.0\nPerf-Budget-ms: 50\nPerf-Verdict: {verdict}\nPerf-Query-SHA: abc123\n"
        );
        match code {
            0 => reply(
                0,
                format!("ok\n\n-- paste into the commit message --\n{block}\n  git add x\n"),
            ),
            1 => reply(1, format!("REGRESSION: new bad plan node\n{block}")),
            other => Ok(CmdOutput {
                code: Some(other),
                stdout: String::new(),
                stderr: "psql: connection refused".to_owned(),
            }),
        }
    }

    fn cx(&self) -> io::Result<CmdOutput> {
        let code = self.cx_exit.lock().map(|code| *code).unwrap_or(1);
        reply(code, String::new())
    }

    pub(super) fn cx_runs(&self) -> Vec<String> {
        self.programs()
            .into_iter()
            .filter_map(|line| line.strip_prefix("sh -c ").map(str::to_owned))
            .filter(|command| command.starts_with("scripts/cx"))
            .collect()
    }

    fn lock_prs(&self) -> io::Result<std::sync::MutexGuard<'_, Vec<Pr>>> {
        self.prs.lock().map_err(|e| io::Error::other(e.to_string()))
    }

    pub(super) fn prs(&self) -> Vec<Pr> {
        self.prs.lock().map(|prs| prs.clone()).unwrap_or_default()
    }

    pub(super) fn programs(&self) -> Vec<String> {
        self.commands
            .lock()
            .map(|cmds| cmds.iter().map(Cmd::line).collect())
            .unwrap_or_default()
    }

    fn create(&self, args: &[String]) -> io::Result<CmdOutput> {
        let branch = arg_after(args, "--head").unwrap_or_default().to_owned();
        let moves = self
            .move_main_on_create
            .lock()
            .map(|mut n| {
                let due = *n > 0;
                *n = n.saturating_sub(1);
                due
            })
            .unwrap_or(false);
        if moves {
            self.scratch.move_main("docs/peer.md").map_err(other)?;
        }
        let mut prs = self.lock_prs()?;
        let url = format!("https://scratch.invalid/pull/{}", prs.len() + 1);
        prs.push(Pr {
            url: url.clone(),
            branch,
            state: PrState::Open,
        });
        reply(0, format!("{url}\n"))
    }

    fn merge(&self, args: &[String]) -> io::Result<CmdOutput> {
        let url = args.get(2).cloned().unwrap_or_default();
        if self.github().refuses_merge {
            return reply(1, "the base branch policy prohibits the merge".to_owned());
        }
        let head = arg_after(args, "--match-head-commit")
            .unwrap_or_default()
            .to_owned();
        let Some(pr) = self.prs().into_iter().find(|pr| pr.url == url) else {
            return reply(1, format!("no pull request {url}"));
        };
        if self.scratch.remote_branch(&pr.branch).as_deref() != Some(head.as_str()) {
            return reply(1, "head commit does not match".to_owned());
        }
        let merged = self.scratch.squash(&pr.branch, &url).map_err(other)?;
        let mut prs = self.lock_prs()?;
        for open in prs.iter_mut().filter(|p| p.url == url) {
            open.state = PrState::Merged(merged.clone());
        }
        reply(0, String::new())
    }

    pub(super) fn github(&self) -> Github {
        self.github.lock().map(|now| *now).unwrap_or_default()
    }

    pub(super) fn set_github(&self, change: impl FnOnce(&mut Github)) {
        if let Ok(mut now) = self.github.lock() {
            change(&mut now);
        }
    }

    pub(super) fn end_pr(&self, state: PrState) {
        if let Ok(mut prs) = self.prs.lock() {
            for pr in prs.iter_mut() {
                pr.state = state.clone();
            }
        }
    }

    pub(super) fn merge_by_hand(&self) -> anyhow::Result<String> {
        let branch = self.prs().pop().map(|pr| pr.branch).unwrap_or_default();
        let sha = self.scratch.squash(&branch, "merged by a person")?;
        self.end_pr(PrState::Merged(sha.clone()));
        Ok(sha)
    }

    fn rollup(&self) -> serde_json::Value {
        let check = |name: &str, status: &str, conclusion: &str| {
            json!({"__typename": "CheckRun", "name": name, "workflowName": "Tests",
                   "status": status, "conclusion": conclusion, "startedAt": "2026-12-26T14:50:23Z"})
        };
        let lint = check("lint", "COMPLETED", "SUCCESS");
        match self.github().checks {
            Checks::Passed => json!([lint, check("units", "COMPLETED", "SUCCESS")]),
            Checks::Running => json!([lint, check("units", "IN_PROGRESS", "")]),
            Checks::Failed => json!([lint, check("units", "COMPLETED", "FAILURE")]),
            Checks::Never => json!([]),
        }
    }

    fn view(&self, args: &[String]) -> io::Result<CmdOutput> {
        let url = args.get(2).cloned().unwrap_or_default();
        let Some(pr) = self.prs().into_iter().find(|pr| pr.url == url) else {
            return reply(1, format!("no pull request {url}"));
        };
        let github = self.github();
        let (state, merged) = match &pr.state {
            PrState::Open => ("OPEN", None),
            PrState::Closed => ("CLOSED", None),
            PrState::Merged(sha) => ("MERGED", Some(json!({"oid": sha}))),
        };
        let opened = chrono::Utc::now() - chrono::TimeDelta::minutes(github.opened_minutes_ago);
        let mergeable = if github.conflict {
            "CONFLICTING"
        } else {
            "MERGEABLE"
        };
        let answer = json!({
            "state": state, "mergeCommit": merged, "mergeable": mergeable,
            "headRefOid": self.scratch.remote_branch(&pr.branch).unwrap_or_default(),
            "headRefName": pr.branch, "createdAt": opened, "statusCheckRollup": self.rollup(),
        });
        reply(0, answer.to_string())
    }

    fn gh(&self, cmd: &Cmd) -> io::Result<CmdOutput> {
        let verb: Vec<&str> = cmd.args.iter().take(2).map(String::as_str).collect();
        match verb.as_slice() {
            ["pr", "create"] => self.create(&cmd.args),
            ["pr", "merge"] => self.merge(&cmd.args),
            ["pr", "view"] => self.view(&cmd.args),
            ["pr", "comment"] => reply(0, String::new()),
            ["run", "list"] => reply(0, "[]".to_owned()),
            _ => reply(2, format!("scratch gh does not know `{}`", cmd.line())),
        }
    }
}

impl CommandRunner for ScratchGh {
    async fn run(&self, cmd: &Cmd) -> io::Result<CmdOutput> {
        if let Ok(mut commands) = self.commands.lock() {
            commands.push(cmd.clone());
        }
        match cmd.program {
            Program::Git => ProcessRunner.run(cmd).await,
            Program::Gh => self.gh(cmd),
            Program::Shell => self.cx(),
            Program::PerfCheck => self.perf(cmd),
        }
    }
}
