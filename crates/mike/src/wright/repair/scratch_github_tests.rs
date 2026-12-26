use std::io;

use serde_json::json;

use super::{CmdOutput, Pr, PrState, ScratchGh, arg_after, other, reply};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::wright::repair) enum Checks {
    Passed,
    Running,
    Failed,
    Never,
}

#[derive(Debug, Clone, Copy)]
pub(in crate::wright::repair) struct Github {
    pub(in crate::wright::repair) checks: Checks,
    pub(in crate::wright::repair) opened_minutes_ago: i64,
    pub(in crate::wright::repair) conflict: bool,
    pub(in crate::wright::repair) refuses_merge: bool,
    pub(in crate::wright::repair) refuses_create: bool,
    pub(in crate::wright::repair) loses_answer: bool,
    pub(in crate::wright::repair) unreadable: bool,
    pub(in crate::wright::repair) locks_branch: bool,
}

impl Default for Github {
    fn default() -> Self {
        Self {
            checks: Checks::Passed,
            opened_minutes_ago: 40,
            conflict: false,
            refuses_merge: false,
            refuses_create: false,
            loses_answer: false,
            unreadable: false,
            locks_branch: false,
        }
    }
}

impl ScratchGh {
    pub(super) fn create(&self, args: &[String]) -> io::Result<CmdOutput> {
        let github = self.github();
        if github.refuses_create {
            return reply(1, "HTTP 502: Bad Gateway".to_owned());
        }
        if github.locks_branch {
            std::fs::write(self.scratch.branch_lock(), "")?;
        }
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
        if github.loses_answer {
            return reply(1, "timed out waiting for the answer".to_owned());
        }
        reply(0, format!("{url}\n"))
    }

    pub(super) fn merge(&self, args: &[String]) -> io::Result<CmdOutput> {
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

    pub(in crate::wright::repair) fn github(&self) -> Github {
        self.github.lock().map(|now| *now).unwrap_or_default()
    }

    pub(in crate::wright::repair) fn set_github(&self, change: impl FnOnce(&mut Github)) {
        if let Ok(mut now) = self.github.lock() {
            change(&mut now);
        }
    }

    pub(in crate::wright::repair) fn end_pr(&self, state: PrState) {
        if let Ok(mut prs) = self.prs.lock() {
            for pr in prs.iter_mut() {
                pr.state = state.clone();
            }
        }
    }

    pub(in crate::wright::repair) fn merge_by_hand(&self) -> anyhow::Result<String> {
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

    pub(super) fn list(&self, args: &[String]) -> io::Result<CmdOutput> {
        let head = arg_after(args, "--head").unwrap_or_default();
        let open: Vec<serde_json::Value> = self
            .prs()
            .into_iter()
            .filter(|pr| pr.branch == head && pr.state == PrState::Open)
            .map(|pr| json!({"url": pr.url, "headRefOid": self.scratch.remote_branch(head)}))
            .collect();
        reply(0, json!(open).to_string())
    }

    pub(super) fn view(&self, args: &[String]) -> io::Result<CmdOutput> {
        let url = args.get(2).cloned().unwrap_or_default();
        let github = self.github();
        if github.unreadable {
            return reply(1, "HTTP 401: Bad credentials".to_owned());
        }
        let Some(pr) = self.prs().into_iter().find(|pr| pr.url == url) else {
            return reply(1, format!("no pull request {url}"));
        };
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
}
