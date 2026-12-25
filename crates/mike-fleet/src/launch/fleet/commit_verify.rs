use super::check::{short, state_for};
use super::check_run::baseline::diagnostics;
use super::checks::normal;
use super::commit_paths::covers;
use super::definition::FleetDefinition;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet::TreeCheckRow;
use crate::store::persistence::fleet_repo::FleetPersist as _;

#[derive(Debug, Clone, Copy)]
pub struct Verifier<'a> {
    pub persist: Option<&'a PersistHandle>,
    pub run: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Evidence {
    NoCheck(String),
    Unchecked(String),
    FailsInMine(Vec<String>),
    FailsElsewhere(String),
    Proven(String),
}

pub struct Verification<'a> {
    pub def: &'a FleetDefinition,
    pub tree: &'a str,
    pub paths: &'a [String],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    pub text: String,
    pub warning: Option<String>,
}

pub async fn verify(verifier: Verifier<'_>, v: Verification<'_>) -> Verified {
    let evidence = gather(verifier, v.def, v.tree, v.paths).await;
    let warning = match &evidence {
        Evidence::FailsInMine(lines) => Some(format!(
            "the check fails at the content of this commit in the files just committed:\n{}",
            lines.join("\n")
        )),
        Evidence::NoCheck(_) if !v.def.check.declared() => how_to_prove(v.def, v.paths),
        _ => None,
    };
    Verified {
        text: describe(&evidence),
        warning,
    }
}

async fn gather(
    verifier: Verifier<'_>,
    def: &FleetDefinition,
    tree: &str,
    paths: &[String],
) -> Evidence {
    if !def.check.declared() {
        return Evidence::NoCheck("the definition's `check.command` is empty".to_string());
    }
    if !super::operation::reusable(def) {
        return Evidence::Unchecked("this operation has no reusable-result contract; the committed revision needs its own check".into());
    }
    let Some(persist) = verifier.persist else {
        return Evidence::NoCheck("no database to read check results from".to_string());
    };
    let state = match state_for(def, tree).await {
        Ok(state) => state,
        Err(why) => return Evidence::Unchecked(why),
    };
    match persist.fleet().find_tree_check(verifier.run, &state).await {
        Ok(Some(row)) => judge(def, &row, paths),
        Ok(None) => Evidence::Unchecked(format!(
            "mike runs `{}` at this commit (state {}) in its clean checkout once it lands, and records the verdict against it; fleet_check reads it",
            def.check.command.trim(),
            short(&state)
        )),
        Err(err) => Evidence::Unchecked(format!("check results could not be read: {err}")),
    }
}

pub fn how_to_prove(def: &FleetDefinition, paths: &[String]) -> Option<String> {
    let operations = &def.execution.operations;
    if operations.is_empty() {
        return None;
    }
    let mut covering: Vec<(usize, String)> = operations
        .iter()
        .filter_map(|(name, operation)| {
            let narrowness = coverage(&operation.inputs, paths)?;
            Some((
                narrowness,
                format!("{name} (`{}`)", operation.command.trim()),
            ))
        })
        .collect();
    covering.sort_by_key(|(narrowness, _)| std::cmp::Reverse(*narrowness));
    let next = if !covering.is_empty() {
        format!(
            "run a declared operation that covers these files, with its exact command in fleet_check, and cite its receipt in your report: {}",
            covering
                .into_iter()
                .map(|(_, named)| named)
                .collect::<Vec<_>>()
                .join(", ")
        )
    } else {
        let names: Vec<&str> = operations.keys().map(String::as_str).collect();
        format!(
            "none of its declared operations ({}) lists these files in `inputs`",
            names.join(", ")
        )
    };
    Some(format!(
        "no check ran on this commit, because the definition's `check.command` is empty; {next}"
    ))
}

fn coverage(inputs: &[String], paths: &[String]) -> Option<usize> {
    inputs
        .iter()
        .map(|input| normal(input))
        .filter_map(|input| {
            if input == "." {
                return Some(0);
            }
            let length = input.len();
            let covering = [input];
            paths
                .iter()
                .any(|path| covers(&covering, path))
                .then_some(length)
        })
        .max()
}

pub fn judge(def: &FleetDefinition, row: &TreeCheckRow, paths: &[String]) -> Evidence {
    let state = short(&row.state).to_string();
    if row.passed() {
        return Evidence::Proven(state);
    }
    let mine: Vec<String> = diagnostics(def, row)
        .into_iter()
        .filter(|d| paths.contains(&d.path))
        .map(|d| format!("- {}:{} {}", d.path, d.line, d.text))
        .collect();
    if mine.is_empty() {
        Evidence::FailsElsewhere(state)
    } else {
        Evidence::FailsInMine(mine)
    }
}

pub fn describe(evidence: &Evidence) -> String {
    match evidence {
        Evidence::NoCheck(why) => format!("not proven; {why}"),
        Evidence::Unchecked(why) => format!("not yet proven; {why}"),
        Evidence::FailsInMine(lines) => format!(
            "not proven: the check fails in these files at the content of this commit ({} line(s)); committed all the same",
            lines.len()
        ),
        Evidence::FailsElsewhere(state) => format!(
            "not proven: the check fails at state {state}, the content of this commit, but not in these files"
        ),
        Evidence::Proven(state) => format!(
            "proven: the check passed at state {state}, the content of this commit under the check's paths"
        ),
    }
}
