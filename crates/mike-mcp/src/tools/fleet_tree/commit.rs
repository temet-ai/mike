use std::borrow::Cow;

use rmcp::model::{CallToolResult, ErrorData as RmcpError, Tool};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::super::{object_schema, parse_args_required, wrap_success};
use super::{TOOL_FLEET_COMMIT, fleet_property};
use crate::client::InspectClient;
use crate::error::McpError;

pub(super) fn tool() -> Tool {
    let schema = object_schema(
        vec![
            fleet_property(),
            (
                "session_id",
                json!({"type": "string", "description": "Your own session id: the seat whose task's files are committed."}),
            ),
            (
                "message",
                json!({"type": "string", "description": "The commit message. The seat and its session are appended as a trailer. Required unless `push_commit` is given."}),
            ),
            (
                "paths",
                json!({"type": "array", "items": {"type": "string"}, "description": "Files or folders to commit, relative to the repository. Default: every changed file the seat's task owns. A shared file must be named here."}),
            ),
            (
                "allow_empty",
                json!({"type": "boolean", "description": "true writes the commit even when no file changed, for a message that must land, such as a closing `Closes #n`. Default false."}),
            ),
            (
                "push",
                json!({"type": "boolean", "description": "false commits without a push, for work that must be reviewed first. No seat's later commit pushes it. Default true."}),
            ),
            (
                "push_commit",
                json!({"type": "string", "description": "Commits nothing: pushes this commit, made earlier with `push: false`, and your task's held commits beneath it. Give it once the commit's review has passed."}),
            ),
        ],
        &["fleet", "session_id"],
    );
    Tool::new(
        Cow::Borrowed(TOOL_FLEET_COMMIT),
        Cow::Borrowed(
            "Commit your task's changed files to the fleet's branch and push. Mutating. Use it in \
             place of `git add`, `git commit` and `git push`. Default: every changed file your \
             task owns; name `paths` to commit a subset, a shared file or any other file. A named \
             folder takes every changed file under it except files another task owns. It never \
             refuses on a judgement: a path outside your task's files, a check that fails in the \
             files committed, or the fleet's commit check (its formatter, for example) failing on \
             them comes back in `warnings`. The repository's own commit hook runs first and can \
             stop the commit. mike writes a `result` note for the commit: what changed, in which \
             files, how it was verified. Returns `{commit: {seat, task, paths, sha, pushed, \
             push_error, push_held, verified, warnings, refused}}`: `push_held` says why a commit \
             was left unpushed and the call that pushes it: you gave `push: false`, or a commit \
             another task holds for its review is beneath it. `refused` holds the reason only when \
             there was nothing to commit (pass `allow_empty: true` to land a message with no \
             file change) or the hook stopped it; `push_error` holds git's words when the commit \
             landed but the push failed. Commits pushed to the branch from outside the fleet are \
             merged in before the push is tried again.",
        ),
        schema,
    )
}

#[derive(Debug, Deserialize)]
struct CommitArgs {
    fleet: String,
    session_id: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    paths: Vec<String>,
    #[serde(default)]
    allow_empty: bool,
    #[serde(default)]
    push: Option<bool>,
    #[serde(default)]
    push_commit: Option<String>,
}

impl CommitArgs {
    fn body(&self) -> Value {
        json!({
            "session": self.session_id,
            "message": self.message,
            "paths": self.paths,
            "allow_empty": self.allow_empty,
            "push": self.push,
            "push_commit": self.push_commit
        })
    }
}

fn unpushed(report: &Value) -> Option<(String, String)> {
    let text = |key: &str| report.get(key).and_then(Value::as_str).unwrap_or_default();
    let committed = report.get("sha").is_some_and(Value::is_string);
    let pushed = report
        .get("pushed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let held = report.get("push_held").is_some_and(Value::is_string);
    (committed && !pushed && !held && !text("repo").is_empty() && !text("branch").is_empty())
        .then(|| (text("repo").to_string(), text("branch").to_string()))
}

const PUSH_ATTEMPTS: usize = 4;
const PUSH_RETRY: std::time::Duration = std::time::Duration::from_millis(800);
const NO_CREDENTIALS: [&str; 3] = [
    "could not read Username",
    "Authentication failed",
    "Permission denied",
];
const BEHIND_ORIGIN: [&str; 3] = ["fetch first", "non-fast-forward", "[rejected]"];

fn origin_args(verb: &str, branch: &str) -> Result<[String; 4], String> {
    if branch.contains([':', '*']) {
        return Err(format!("`{branch}` is not a branch name git accepts"));
    }
    Ok([verb, "-q", "origin", &format!("refs/heads/{branch}")].map(str::to_string))
}

async fn git_origin(repo: &str, verb: &str, branch: &str) -> Result<(), String> {
    let args = origin_args(verb, branch)?;
    let output = tokio::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .await;
    match output {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
        Err(e) => Err(format!("git {verb} could not run: {e}")),
    }
}

fn behind_origin(git_said: &str) -> bool {
    BEHIND_ORIGIN.iter().any(|sign| git_said.contains(sign))
}

async fn bring_in_origin(
    client: &InspectClient,
    fleet: &str,
    repo: &str,
    branch: &str,
) -> Result<(), String> {
    git_origin(repo, "fetch", branch).await?;
    let merged = client
        .integrate_fleet(fleet)
        .await
        .map_err(|e| e.to_string())?;
    match merged.get("problem").and_then(Value::as_str) {
        Some(why) => Err(why.to_string()),
        None => Ok(()),
    }
}

async fn push_with_retries(
    client: &InspectClient,
    fleet: &str,
    repo: &str,
    branch: &str,
) -> Result<(), String> {
    let mut last = String::new();
    for attempt in 0..PUSH_ATTEMPTS {
        if attempt > 0 {
            tokio::time::sleep(PUSH_RETRY).await;
        }
        match git_origin(repo, "push", branch).await {
            Ok(()) => return Ok(()),
            Err(why) if NO_CREDENTIALS.iter().any(|sign| why.contains(sign)) => return Err(why),
            Err(why) => {
                if behind_origin(&why) {
                    bring_in_origin(client, fleet, repo, branch).await?;
                }
                last = why;
            }
        }
    }
    Err(last)
}

async fn push_from_this_session(client: &InspectClient, fleet: &str, report: &mut Value) {
    let Some((repo, branch)) = unpushed(report) else {
        return;
    };
    let outcome = push_with_retries(client, fleet, &repo, &branch).await;
    let Some(fields) = report.as_object_mut() else {
        return;
    };
    match outcome {
        Ok(()) => {
            fields.insert("pushed".to_string(), Value::Bool(true));
            fields.insert("push_error".to_string(), Value::Null);
        }
        Err(why) => {
            fields.insert("push_error".to_string(), Value::String(why));
        }
    }
}

pub(super) async fn call(
    client: &InspectClient,
    arguments: Option<Map<String, Value>>,
) -> Result<CallToolResult, RmcpError> {
    let args = parse_args_required::<CommitArgs>(arguments)?;
    let mut value = client
        .commit_fleet(&args.fleet, &args.body())
        .await
        .map_err(McpError::into_rmcp)?;
    push_from_this_session(client, &args.fleet, &mut value).await;
    Ok(wrap_success("commit", value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_commit_the_server_could_not_push_is_pushed_from_the_session() {
        let landed = json!({"sha": "abc", "pushed": false, "repo": "/srv/p", "branch": "main"});
        assert_eq!(
            unpushed(&landed),
            Some(("/srv/p".to_string(), "main".to_string()))
        );
        assert_eq!(
            unpushed(&json!({"sha": "abc", "pushed": true, "repo": "/srv/p", "branch": "main"})),
            None
        );
        assert_eq!(
            unpushed(&json!({"sha": null, "pushed": false, "repo": "/srv/p", "branch": "main"})),
            None
        );
        assert_eq!(unpushed(&json!({"sha": "abc", "pushed": false})), None);
        let mut held = landed;
        held["push_held"] = json!("commit abc waits for its review");
        assert_eq!(unpushed(&held), None);
    }

    #[test]
    fn a_commit_without_a_push_and_a_later_push_reach_the_server_as_they_were_asked()
    -> anyhow::Result<()> {
        let asked = |arguments: Value| -> anyhow::Result<Value> {
            Ok(serde_json::from_value::<CommitArgs>(arguments)?.body())
        };
        let held = asked(json!({"fleet": "f", "session_id": "s", "message": "m", "push": false}))?;
        assert_eq!(
            (&held["push"], &held["message"]),
            (&json!(false), &json!("m"))
        );
        let later = asked(json!({"fleet": "f", "session_id": "s", "push_commit": "abc"}))?;
        assert_eq!(later["push_commit"], json!("abc"));
        assert_eq!(later["push"], Value::Null);
        Ok(())
    }

    #[test]
    fn a_branch_is_named_to_git_by_its_full_reference_so_it_cannot_read_as_an_option() {
        assert_eq!(
            origin_args("push", "--tags"),
            Ok(["push", "-q", "origin", "refs/heads/--tags"].map(str::to_string))
        );
    }

    #[test]
    fn a_branch_that_names_another_destination_or_every_branch_is_refused() {
        for branch in ["main:refs/heads/other", "*"] {
            assert_eq!(
                origin_args("push", branch),
                Err(format!("`{branch}` is not a branch name git accepts"))
            );
        }
    }

    #[test]
    fn a_push_refused_for_being_behind_is_told_from_any_other_refusal() {
        assert!(behind_origin(
            " ! [rejected]        main -> main (fetch first)\nerror: failed to push some refs"
        ));
        assert!(!behind_origin(
            "fatal: could not read Username for 'https://github.com'"
        ));
    }
}
