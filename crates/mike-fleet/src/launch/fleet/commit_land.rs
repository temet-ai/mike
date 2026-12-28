use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

use super::commit::text;
use super::watch::git;

const ANSWER_WITHIN: Duration = Duration::from_secs(10);

pub struct Ready {
    pub sha: String,
    reference: String,
    to_git: ChildStdin,
    from_git: Lines<BufReader<ChildStdout>>,
    _git: Child,
}

impl Ready {
    pub async fn prepare(
        repo: &str,
        branch: &str,
        (head, tree): (&str, &str),
        message: &str,
    ) -> Result<Self, String> {
        let write = ["commit-tree", tree, "-p", head, "-m", message];
        let sha = text(git(repo, &write, None).await).ok_or("commit-tree failed")?;
        let mut child = Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["update-ref", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("git update-ref could not run: {e}"))?;
        let to_git = child.stdin.take().ok_or("git update-ref took no input")?;
        let from_git = child.stdout.take().ok_or("git update-ref gave no output")?;
        let mut ready = Self {
            reference: format!("refs/heads/{branch}"),
            sha,
            to_git,
            from_git: BufReader::new(from_git).lines(),
            _git: child,
        };
        let ask = format!(
            "start\nupdate {} {} {head}\nprepare\n",
            ready.reference, ready.sha
        );
        if ready.ask(&ask, "prepare: ok").await.is_some() {
            return Ok(ready);
        }
        Err(match ready.tip(repo).await {
            Some(tip) if tip == head => format!(
                "git did not hold {} for the commit: another git command may hold it, or this git is older than 2.34; try again",
                ready.reference
            ),
            _ => "the branch moved while the commit was being written; try again".to_string(),
        })
    }

    pub async fn land(mut self, repo: &str) -> Result<String, String> {
        if self.ask("commit\n", "commit: ok").await.is_some()
            || self.tip(repo).await.as_ref() == Some(&self.sha)
        {
            return Ok(self.sha);
        }
        Err(format!(
            "git could not move the branch to {}; try again",
            self.sha
        ))
    }

    async fn tip(&self, repo: &str) -> Option<String> {
        text(git(repo, &["rev-parse", "--verify", &self.reference], None).await)
    }

    async fn ask(&mut self, words: &str, wanted: &str) -> Option<()> {
        let answered = async {
            self.to_git.write_all(words.as_bytes()).await.ok()?;
            self.to_git.flush().await.ok()?;
            while let Some(line) = self.from_git.next_line().await.ok()? {
                if line == wanted {
                    return Some(());
                }
            }
            None
        };
        tokio::time::timeout(ANSWER_WITHIN, answered).await.ok()?
    }
}

#[cfg(test)]
#[path = "commit_land_tests.rs"]
mod tests;
