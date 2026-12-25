use super::super::branch_name::BranchName;
use super::super::commit::{CommitReport, CommitRequest};
use super::super::definition::FleetDefinition;
use super::super::seated::Seated;
use super::{git_said, push, push_commits};

const HELD_REFS: &str = "refs/mike/held/";
const SHA_SHOWN: usize = 10;

#[derive(Debug, Clone, Copy)]
pub struct Branch<'a> {
    pub repo: &'a str,
    pub name: &'a str,
    pub run: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Held {
    reference: String,
    task: String,
    sha: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sent {
    pub pushed: bool,
    pub push_error: Option<String>,
    pub push_held: Option<String>,
}

impl Sent {
    fn said(outcome: Result<(), String>) -> Self {
        let push_error = outcome.err().map(|words| match words.trim() {
            "" => "git push failed and said nothing".to_string(),
            said => said.to_string(),
        });
        Self {
            pushed: push_error.is_none(),
            push_error,
            push_held: None,
        }
    }

    fn held(words: String) -> Self {
        Self {
            push_held: Some(words),
            ..Self::default()
        }
    }
}

fn reference(branch: Branch<'_>, task: &str, sha: &str) -> Result<String, String> {
    BranchName::parse(&format!("{}/{task}", branch.run))
        .map_err(|_| format!("task `{task}` has a name git does not accept, so its commit cannot be held back from a push"))?;
    Ok(format!("{HELD_REFS}{}/{task}/{sha}", branch.run))
}

fn held_by(branch: Branch<'_>, reference: &str) -> Option<Held> {
    let own = reference
        .strip_prefix(HELD_REFS)?
        .strip_prefix(branch.run)?
        .strip_prefix('/')?;
    let (task, sha) = own.rsplit_once('/')?;
    Some(Held {
        reference: reference.to_string(),
        task: task.to_string(),
        sha: sha.to_string(),
    })
}

async fn contains(repo: &str, tip: &str, sha: &str) -> bool {
    git_said(repo, &["merge-base", "--is-ancestor", sha, tip])
        .await
        .is_ok()
}

async fn forget(repo: &str, held: &Held) -> Result<(), String> {
    git_said(repo, &["update-ref", "-d", &held.reference])
        .await
        .map(|_| ())
}

async fn waiting(branch: Branch<'_>) -> Result<Vec<Held>, String> {
    let name = BranchName::parse(branch.name)?;
    let listed = git_said(
        branch.repo,
        &["for-each-ref", "--format=%(refname)", HELD_REFS],
    )
    .await?;
    let mut waiting = Vec::new();
    for held in listed.lines().filter_map(|line| held_by(branch, line)) {
        if contains(branch.repo, &name.reference(), &held.sha).await
            && !contains(branch.repo, &name.on_origin(), &held.sha).await
        {
            waiting.push(held);
        } else {
            forget(branch.repo, &held).await?;
        }
    }
    Ok(waiting)
}

async fn oldest(repo: &str, held: Vec<Held>) -> Option<Held> {
    let mut held = held.into_iter();
    let mut oldest = held.next()?;
    for next in held {
        if contains(repo, &oldest.sha, &next.sha).await {
            oldest = next;
        }
    }
    Some(oldest)
}

fn shown(sha: &str) -> &str {
    &sha[..sha.len().min(SHA_SHOWN)]
}

fn own_words(sha: &str) -> String {
    format!(
        "commit {} is not pushed, and no other seat's commit pushes it. When its review has passed, push it with fleet_commit and push_commit \"{sha}\"",
        shown(sha)
    )
}

fn beneath_words(sha: &str, held: &Held) -> String {
    format!(
        "commit {} is not pushed: commit {} of task {} is beneath it on the branch and waits for its review. Both go out when the seat of {} calls fleet_commit with push_commit \"{}\"",
        shown(sha),
        shown(&held.sha),
        held.task,
        held.task,
        held.sha
    )
}

async fn send(branch: Branch<'_>, sha: &str) -> Sent {
    let held = match waiting(branch).await {
        Ok(held) => held,
        Err(why) => {
            return Sent::held(format!(
                "commit {} is not pushed: mike could not read which commits wait for a review: {why}",
                shown(sha)
            ));
        }
    };
    let Some(first) = oldest(branch.repo, held).await else {
        return Sent::said(push(branch.repo, branch.name).await);
    };
    if contains(branch.repo, sha, &first.sha).await {
        return Sent::held(beneath_words(sha, &first));
    }
    let sent = Sent::said(push_commits(branch.repo, &format!("{}^", first.sha), branch.name).await);
    let push_held = sent.push_error.is_some().then(|| {
        format!(
            "commit {} is not pushed yet, and commit {} of task {} above it waits for its review; ask again with push_commit \"{sha}\"",
            shown(sha),
            shown(&first.sha),
            first.task
        )
    });
    Sent { push_held, ..sent }
}

pub fn may_hold(branch: Branch<'_>, task: &str, request: &CommitRequest) -> Result<(), String> {
    if request.message.trim().is_empty() {
        return Err(
            "give a `message` to commit, or `push_commit` with the sha of a commit you held back"
                .to_string(),
        );
    }
    if request.push == Some(false) {
        reference(branch, task, "sha")?;
    }
    Ok(())
}

pub async fn after_commit(
    branch: Branch<'_>,
    task: &str,
    sha: &str,
    request: &CommitRequest,
) -> Sent {
    if request.push != Some(false) {
        return send(branch, sha).await;
    }
    let kept = match reference(branch, task, sha) {
        Ok(reference) => git_said(branch.repo, &["update-ref", &reference, sha]).await,
        Err(why) => Err(why),
    };
    Sent::held(match kept {
        Ok(_) => own_words(sha),
        Err(why) => format!(
            "commit {} is not pushed, but mike could not mark it as held, so the next commit of any seat pushes it: {why}",
            shown(sha)
        ),
    })
}

async fn release(
    branch: Branch<'_>,
    task: Option<&str>,
    named: &str,
) -> Result<(String, Sent), String> {
    let unknown = || {
        format!(
            "`{named}` is not a commit of the fleet's branch `{}`",
            branch.name
        )
    };
    if named.starts_with('-') {
        return Err(unknown());
    }
    let sha = git_said(
        branch.repo,
        &[
            "rev-parse",
            "--verify",
            "-q",
            &format!("{named}^{{commit}}"),
        ],
    )
    .await
    .map_err(|_| unknown())?;
    let tip = BranchName::parse(branch.name)?.reference();
    if !contains(branch.repo, &tip, &sha).await {
        return Err(unknown());
    }
    let mine = |held: &Held| task.is_none_or(|task| task == held.task);
    let held = waiting(branch).await?;
    if let Some(other) = held.iter().find(|held| held.sha == sha && !mine(held)) {
        return Err(format!(
            "commit {} waits for the review of task {}; the seat of {} pushes it",
            shown(&sha),
            other.task,
            other.task
        ));
    }
    for own in held.iter().filter(|held| mine(held)) {
        if contains(branch.repo, &sha, &own.sha).await {
            forget(branch.repo, own).await?;
        }
    }
    let sent = send(branch, &sha).await;
    Ok((sha, sent))
}

pub async fn push_named(
    (def, seated, run): (&FleetDefinition, &Seated, &str),
    request: &CommitRequest,
    named: &str,
) -> CommitReport {
    let mut report = CommitReport {
        seat: "?".to_string(),
        task: "?".to_string(),
        verified: "nothing committed".to_string(),
        repo: def.repo.clone(),
        branch: def.branch.clone(),
        ..CommitReport::default()
    };
    let Some(seat) = seated.seat(request.session) else {
        report.refused = Some(format!(
            "session {} holds no seat in this fleet",
            request.session
        ));
        return report;
    };
    report.seat.clone_from(&seat.name);
    report.task = seat.task.clone().unwrap_or_default();
    if !request.message.trim().is_empty() || !request.paths.is_empty() {
        report.warnings.push(
            "nothing was committed: with `push_commit` the message and paths are not used"
                .to_string(),
        );
    }
    let branch = Branch {
        repo: &def.repo,
        name: &def.branch,
        run,
    };
    match release(branch, seat.task.as_deref(), named.trim()).await {
        Ok((sha, sent)) => {
            report.sha = Some(sha);
            report.pushed = sent.pushed;
            report.push_error = sent.push_error;
            report.push_held = sent.push_held;
        }
        Err(why) => report.refused = Some(why),
    }
    report
}

#[cfg(test)]
#[path = "push_hold_tests.rs"]
mod tests;
