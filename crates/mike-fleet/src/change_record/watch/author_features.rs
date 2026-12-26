use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::author_jev::{Facts, UNKNOWN, WHO, could_write, key, ran_during, rewrites_the_folder};
use crate::change_record::ShellRun;

pub const VERSION: &str = "author_features_v1";
const FOLDER_CHARS: usize = 3;
const MANY_RUNS: f64 = 3.0;

struct Named<'a> {
    path: &'a str,
    name: &'a str,
    folder: &'a str,
}

impl<'a> Named<'a> {
    fn of(path: &'a str) -> Self {
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        Self {
            path,
            name,
            folder: folder.rsplit('/').next().unwrap_or_default(),
        }
    }
}

fn says(runs: &[&ShellRun], text: &str, least: usize) -> bool {
    text.chars().count() >= least
        && runs
            .iter()
            .filter_map(|run| run.command.as_deref())
            .any(|command| command.contains(text))
}

fn seconds(from: DateTime<Utc>, to: DateTime<Utc>) -> f64 {
    (to - from).num_milliseconds().max(0) as f64 / 1000.0
}

fn overlap(runs: &[&ShellRun], file: &Facts<'_>) -> f64 {
    let whole = seconds(file.changed.from, file.changed.to);
    if whole <= 0.0 {
        return 1.0;
    }
    runs.iter()
        .map(|run| {
            let from = run.started.max(file.changed.from);
            let to = run.finished.unwrap_or(file.changed.to).min(file.changed.to);
            seconds(from, to) / whole
        })
        .fold(0.0, f64::max)
}

fn numbers_of(session: i64, file: &Facts<'_>, named: &Named<'_>) -> BTreeMap<&'static str, f64> {
    let runs: Vec<&ShellRun> = file
        .runs
        .iter()
        .filter(|run| run.session_id == session && ran_during(run, file))
        .collect();
    let edited = file
        .calls
        .iter()
        .any(|call| call.session_id == session && could_write(call, file));
    let rewrites = runs
        .iter()
        .filter_map(|run| run.command.as_deref())
        .any(rewrites_the_folder);
    let flag = |yes: bool| f64::from(u8::from(yes));
    BTreeMap::from([
        ("edited", flag(edited)),
        ("names_path", flag(says(&runs, named.path, 1))),
        ("names_name", flag(says(&runs, named.name, 1))),
        (
            "names_folder",
            flag(says(&runs, named.folder, FOLDER_CHARS)),
        ),
        ("rewrites_git", flag(rewrites)),
        ("runs", (runs.len() as f64).ln_1p() / MANY_RUNS),
        (
            "running",
            flag(runs.iter().any(|run| run.finished.is_none())),
        ),
        ("overlap", overlap(&runs, file)),
    ])
}

pub fn learning(candidates: &[i64], file: &Facts<'_>) -> Value {
    let named = Named::of(file.path);
    let mut each: Vec<(i64, BTreeMap<&str, f64>)> = candidates
        .iter()
        .map(|session| (*session, numbers_of(*session, file, &named)))
        .collect();
    let namers = each
        .iter()
        .filter(|(_, numbers)| numbers["names_name"] > 0.0)
        .count();
    for (_, numbers) in &mut each {
        let alone = namers == 1 && numbers["names_name"] > 0.0;
        numbers.insert("only_namer", f64::from(u8::from(alone)));
    }
    let mut flat = serde_json::Map::new();
    for (session, numbers) in each {
        for (name, number) in numbers {
            flat.insert(format!("opt/{}/{name}", key(session)), json!(number));
        }
    }
    flat.insert(format!("opt/{UNKNOWN}/none"), json!(1.0));
    flat.insert(
        format!("opt/{UNKNOWN}/nobody_names"),
        json!(f64::from(u8::from(namers == 0))),
    );
    json!({ WHO: flat })
}

#[cfg(test)]
#[path = "author_features_tests.rs"]
mod tests;
