use std::sync::OnceLock;

use dashmap::DashMap;
use serde_json::json;

use super::check::{Asker, Verdict, short, short_commit, state_for};
use super::check_report::answer;
use super::commit::ownership;
use super::commit_maker::{Made, Maker, Unknown, made};
use super::commit_note::{Draft, store};
use super::definition::FleetDefinition;
use super::diagnostics::Diagnostic;
use super::seated::Seated;
use crate::store::persistence::PersistHandle;

const LOOK_BACK: &str = "200";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proof {
    pub sha: String,
    pub proven: bool,
}

fn checked() -> &'static DashMap<String, String> {
    static CHECKED: OnceLock<DashMap<String, String>> = OnceLock::new();
    CHECKED.get_or_init(DashMap::new)
}

async fn landed_since(
    persist: &PersistHandle,
    repo: &str,
    last: Option<&str>,
    commit: &str,
) -> Result<Vec<Made>, Unknown> {
    let range = match last {
        Some(last) if last != commit => format!("{last}..{commit}"),
        _ => commit.to_string(),
    };
    made(Some(persist), repo, &["--reverse", "-n", LOOK_BACK, &range]).await
}

async fn landed_at(
    persist: &PersistHandle,
    repo: &str,
    commit: &str,
) -> Result<Option<Maker>, Unknown> {
    let landed = made(Some(persist), repo, &["-n", "1", commit]).await?;
    Ok(landed
        .into_iter()
        .find(|landed| landed.sha == commit)
        .and_then(|landed| landed.maker))
}

pub async fn next_commit(
    persist: &PersistHandle,
    def: &FleetDefinition,
    seated: &Seated,
    run: &str,
    head: &str,
) -> Option<String> {
    let last = checked().get(run).map(|commit| commit.clone());
    if last.as_deref() == Some(head) {
        return None;
    }
    landed_since(persist, &def.repo, last.as_deref(), head)
        .await
        .inspect_err(Unknown::log)
        .ok()?
        .into_iter()
        .find(|commit| {
            let maker = commit.maker.as_ref();
            maker.is_some_and(|maker| ownership(def, seated, maker.session).is_some())
        })
        .map(|commit| commit.sha)
}

pub async fn record(persist: &PersistHandle, def: &FleetDefinition, run: &str, verdict: &Verdict) {
    if !super::check_report::verified(verdict) {
        return;
    }
    let maker = match landed_at(persist, &def.repo, &verdict.commit).await {
        Ok(maker) => maker,
        Err(unknown) => {
            unknown.log();
            return;
        }
    };
    checked().insert(run.to_string(), verdict.commit.clone());
    let Some(maker) = maker else {
        return;
    };
    let seated = Seated::of_run(persist, run, def).await;
    let Some(owner) = ownership(def, &seated, maker.session) else {
        return;
    };
    let proven = verdict.row.passed()
        && state_for(def, &verdict.commit)
            .await
            .is_ok_and(|state| state == verdict.row.state);
    let proofs = [Proof {
        sha: verdict.commit.clone(),
        proven,
    }];
    let who = Asker {
        seat: owner.seat,
        owned: owner.owned,
        everything: false,
    };
    let mine = answer(def, &who, verdict).mine;
    let note = draft((&owner.task, &who.seat), verdict, &proofs, &mine);
    store(persist, maker.session, &note).await;
}

fn headline(task: &str, verdict: &Verdict, proofs: &[Proof], mine: &[Diagnostic]) -> String {
    let command = verdict.row.command.trim();
    let at = short_commit(&verdict.commit);
    let proven = proofs.iter().filter(|p| p.proven).count();
    if !verdict.row.passed() {
        let place = if mine.is_empty() {
            "not in this task's files"
        } else {
            "in this task's files"
        };
        return format!("{task}: `{command}` failed at commit {at}, {place}");
    }
    format!(
        "{task}: `{command}` passed at commit {at}; {proven} of {} commit(s) proven",
        proofs.len()
    )
}

fn proof_line(proof: &Proof) -> String {
    let why = if proof.proven {
        "proven: the check passed at its content"
    } else {
        "not proven: the check did not pass at its content"
    };
    format!("- {} {why}", proof.sha)
}

pub fn draft(
    (task, seat): (&str, &str),
    verdict: &Verdict,
    proofs: &[Proof],
    mine: &[Diagnostic],
) -> Draft {
    let mut parts = vec![format!(
        "`{}` {} at commit {} (state {}), run by mike in its clean checkout of that commit.",
        verdict.row.command.trim(),
        if verdict.row.passed() {
            "passed"
        } else {
            "failed"
        },
        verdict.commit,
        short(&verdict.row.state)
    )];
    let lines: Vec<String> = proofs.iter().map(proof_line).collect();
    parts.push(format!(
        "This task's commits it covers:\n{}",
        lines.join("\n")
    ));
    if !mine.is_empty() {
        let errors: Vec<String> = mine
            .iter()
            .map(|d| format!("- {}:{} {}", d.path, d.line, d.text))
            .collect();
        parts.push(format!(
            "Errors in this task's files:\n{}",
            errors.join("\n")
        ));
    }
    Draft {
        title: headline(task, verdict, proofs, mine),
        body: parts.join("\n\n"),
        tags: vec!["check".to_string(), task.to_string()],
        data: json!({
            "task": task,
            "seat": seat,
            "checked_commit": verdict.commit,
            "state": verdict.row.state,
            "passed": verdict.row.passed(),
            "commits": proofs
                .iter()
                .map(|p| json!({"sha": p.sha, "proven": p.proven}))
                .collect::<Vec<_>>(),
            "mine": mine,
        }),
    }
}
