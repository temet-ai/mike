use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::logs::{LogLine, Origin, newest_log, read_tail};
use super::logs_collect::{Format, MIKE_JSON, parse_source};
use super::logs_identity::Identity;
use super::logs_pairs::{SAME, may_be_one, numbers, pair_key};
use super::logs_template::{POINT, TEMPLATE_VERSION, parts, similar};
use crate::llm::decisions::learning::{self, NewExample, Synced};
use crate::store::persistence::web_repo::WebPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub(crate) const CALL_SITE: &str = "call_site";
const VERSION: i32 = 1;
const LEVELS: [&str; 2] = ["WARN", "ERROR"];
const LOOK_BACK_HOURS: i64 = 6;
const MOST_EXAMPLES: usize = 500;

static OWN_LOG: OnceLock<PathBuf> = OnceLock::new();

type Statement<'a> = (&'a str, String, String);

#[derive(Debug, Clone, Copy)]
struct Seen {
    first: DateTime<Utc>,
    last: DateTime<Utc>,
}

type Spans = BTreeMap<Uuid, Seen>;

fn statements(lines: &[LogLine]) -> BTreeMap<Statement<'_>, Spans> {
    let mut found: BTreeMap<Statement<'_>, Spans> = BTreeMap::new();
    for line in lines {
        let known = Identity::of(line);
        let (Some(site), Some(origin)) = (known.site, line.origin.as_ref()) else {
            continue;
        };
        let seen = found
            .entry((line.target.as_str(), known.event, site))
            .or_default()
            .entry(origin.machine)
            .or_insert(Seen {
                first: line.at,
                last: line.at,
            });
        seen.first = seen.first.min(line.at);
        seen.last = seen.last.max(line.at);
    }
    found
}

fn ran_in_one_build(a: &Spans, b: &Spans) -> bool {
    a.iter().any(|(machine, one)| {
        b.get(machine)
            .is_some_and(|other| one.first <= other.last && other.first <= one.last)
    })
}

fn proven(a: (&Statement<'_>, &Spans), b: (&Statement<'_>, &Spans)) -> Option<bool> {
    let ((_, event_a, site_a), (_, event_b, site_b)) = (a.0, b.0);
    if site_a == site_b {
        return similar(parts(event_a).0, parts(event_b).0).then_some(true);
    }
    ran_in_one_build(a.1, b.1).then_some(false)
}

fn both_known_at(a: &Spans, b: &Spans) -> Option<DateTime<Utc>> {
    let first = |spans: &Spans| spans.values().map(|seen| seen.first).min();
    Some(first(a)?.max(first(b)?))
}

pub(crate) fn examples_of(lines: &[LogLine]) -> Vec<NewExample> {
    let found = statements(lines);
    let all: Vec<(&Statement<'_>, &Spans)> = found.iter().collect();
    let mut answers: BTreeMap<String, Vec<NewExample>> = BTreeMap::new();
    for (at, a) in all.iter().enumerate() {
        for b in &all[at + 1..] {
            let ((target, event_a, _), (other, event_b, _)) = (a.0, b.0);
            if target != other || event_a == event_b || !may_be_one(event_a, event_b) {
                continue;
            }
            let (Some(is_one), Some(known_at)) = (proven(*a, *b), both_known_at(a.1, b.1)) else {
                continue;
            };
            let key = pair_key(target, event_a, event_b);
            let example = NewExample {
                point: POINT.to_owned(),
                variant: TEMPLATE_VERSION.to_owned(),
                axis: SAME.to_owned(),
                item_key: key.clone(),
                group_key: format!("log:{target}"),
                session_id: None,
                decided_at: known_at,
                available_at: known_at,
                features: numbers(event_a, event_b),
                target: is_one.to_string(),
                incumbent: Some(false.to_string()),
                ask: None,
                writer: "code".to_owned(),
                source: CALL_SITE.to_owned(),
                source_version: VERSION,
                source_key: key.clone(),
            };
            answers.entry(key).or_default().push(example);
        }
    }
    answers
        .into_values()
        .filter(|found| found.iter().all(|one| one.target == found[0].target))
        .filter_map(|found| found.into_iter().next())
        .take(MOST_EXAMPLES)
        .collect()
}

async fn stored(
    persist: &PersistHandle,
    keys: &[String],
) -> Result<BTreeSet<String>, PersistError> {
    crate::metrics::time_db("log_pairs_stored", async move {
        let found: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT source_key FROM decisions.learning_examples
              WHERE point = $1 AND source = $2 AND source_version = $3 AND item_key = ANY($4)",
        )
        .bind(POINT)
        .bind(CALL_SITE)
        .bind(VERSION)
        .bind(keys)
        .fetch_all(persist.pool())
        .await?;
        Ok(found.into_iter().collect())
    })
    .await
}

pub(crate) fn read_own_log_in(folder: Option<&Path>) {
    if let Some(folder) = folder {
        OWN_LOG.get_or_init(|| folder.to_path_buf());
    }
}

pub(crate) async fn own_lines(
    folder: &Path,
    machine: Uuid,
    since: DateTime<Utc>,
) -> Result<Vec<LogLine>, String> {
    let text = read_tail(&newest_log(folder).await?).await?;
    let origin = Origin {
        machine,
        source: MIKE_JSON.to_owned(),
    };
    Ok(parse_source(&text, Format::Json)
        .into_iter()
        .filter(|line| line.at >= since)
        .map(|line| LogLine {
            origin: Some(origin.clone()),
            ..line
        })
        .collect())
}

pub(crate) async fn sync(persist: &PersistHandle) -> Result<Synced, PersistError> {
    let since = Utc::now() - Duration::hours(LOOK_BACK_HOURS);
    let mut lines = Vec::new();
    for level in LEVELS {
        let rows = persist.web().recent_wright_log_lines(since, level).await?;
        lines.extend(rows.into_iter().map(LogLine::from));
    }
    if let Some((folder, machine)) = OWN_LOG.get().zip(persist.host_machine()) {
        match own_lines(folder, machine, since).await {
            Ok(own) => lines.extend(own),
            Err(why) => tracing::warn!(why, "log pairs: mike's own log could not be read"),
        }
    }
    let mut examples = examples_of(&lines);
    if examples.is_empty() {
        return Ok(Synced::default());
    }
    let keys: Vec<String> = examples.iter().map(|one| one.source_key.clone()).collect();
    let known = stored(persist, &keys).await?;
    examples.retain(|one| !known.contains(&one.source_key));
    learning::upsert_examples(persist, &examples).await
}

#[cfg(test)]
#[path = "logs_evidence_tests.rs"]
mod tests;
