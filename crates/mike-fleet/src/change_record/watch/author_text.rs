use std::collections::{BTreeMap, BTreeSet};

use super::author::{Authorship, Proof};
use crate::change_record::ShellRun;

const LINE_CHARS: usize = 12;
const LEAST_CHARS: usize = 40;
const LEAST_SHARE: f64 = 0.5;
const CLEAR_LEAD: f64 = 2.0;

pub fn added_lines<'a>(before: Option<&str>, after: &'a str) -> BTreeSet<&'a str> {
    let known: BTreeSet<&str> = before.unwrap_or_default().lines().map(str::trim).collect();
    after
        .lines()
        .map(str::trim)
        .filter(|line| line.chars().count() >= LINE_CHARS && !known.contains(line))
        .collect()
}

fn holds<'a>(run: &ShellRun, lines: &BTreeSet<&'a str>) -> BTreeSet<&'a str> {
    let command = run.command.as_deref().unwrap_or_default();
    lines
        .iter()
        .copied()
        .filter(|line| command.contains(line))
        .collect()
}

fn clear_winner(shares: &BTreeMap<i64, f64>) -> Option<i64> {
    let (session, best) = shares.iter().max_by(|a, b| a.1.total_cmp(b.1))?;
    let alone = shares
        .iter()
        .all(|(other, share)| other == session || share * CLEAR_LEAD <= *best);
    (*best >= LEAST_SHARE && alone).then_some(*session)
}

pub fn proven_by_text(runs: &[ShellRun], before: Option<&str>, after: &str) -> Option<Authorship> {
    let lines = added_lines(before, after);
    if lines.iter().map(|line| line.len()).sum::<usize>() < LEAST_CHARS {
        return None;
    }
    let mut held: BTreeMap<i64, BTreeSet<&str>> = BTreeMap::new();
    for run in runs {
        held.entry(run.session_id)
            .or_default()
            .extend(holds(run, &lines));
    }
    let shares = held
        .iter()
        .map(|(session, found)| (*session, found.len() as f64 / lines.len() as f64))
        .collect();
    let session = clear_winner(&shares)?;
    let nobody_else = held
        .iter()
        .all(|(other, found)| *other == session || found.is_empty());
    let run = runs
        .iter()
        .filter(|run| run.session_id == session)
        .max_by_key(|run| (holds(run, &lines).len(), run.started, run.tool_use_id))?;
    let is_whole = nobody_else && holds(run, &lines).len() == lines.len();
    Some(Authorship::Proven {
        session,
        tool_use_id: run.tool_use_id,
        by: if is_whole {
            Proof::WholeText
        } else {
            Proof::CommandText
        },
    })
}

#[cfg(test)]
#[path = "author_text_tests.rs"]
mod tests;
