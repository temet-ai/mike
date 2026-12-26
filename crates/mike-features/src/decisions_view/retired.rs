use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::llm::decisions::registry::RETIRED;
use crate::llm::decisions::view::RetiredPoint;
use crate::store::persistence::{PersistError, PersistHandle};

const USES: &[(&str, &str)] = &[
    (
        "commit_message",
        "Landed changes with their messages, to check against facts reviewed apart.",
    ),
    (
        "criteria_contract",
        "What was first asked and on which conditions, to rebuild single obligations and check each.",
    ),
    (
        "criteria_source",
        "Requests, amendments and candidate threads, to test how a thread is found.",
    ),
    (
        "ended_on",
        "How turns ended and what they claimed, to check against what was delivered.",
    ),
    (
        "note_gate",
        "Notes with the open issue and the visible answer, to see whether the concern still stood.",
    ),
    (
        "rule_check",
        "Rules, files and commands, to replay on the original files and look for real violations.",
    ),
    (
        "steerer_checklist",
        "Requirements and claimed completion, to check for missing proof.",
    ),
    (
        "step_class",
        "Sentences and turn endings, for history only.",
    ),
    (
        "text_origin",
        "Who launched a prompt and how, to check the rules in code that now say who wrote it.",
    ),
    (
        "turn_guard_precheck",
        "Proposed notes and what was already disclosed, to count needless interruptions.",
    ),
    (
        "verifier_precheck",
        "Proposed nudges with earlier work and open jobs, to check the obligation as it stood then.",
    ),
    (
        "wake_recheck",
        "Concerns and what happened in between, as examples of timing once each is checked.",
    ),
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RetiredShown {
    pub name: &'static str,
    pub first_asked_at: Option<DateTime<Utc>>,
    pub last_asked_at: Option<DateTime<Utc>>,
    pub records: i64,
    pub labelled: i64,
    pub question_sets: Vec<String>,
    #[serde(rename = "use")]
    pub used_for: &'static str,
}

#[derive(Debug, Serialize)]
pub struct RetiredReport {
    pub points: Vec<RetiredShown>,
}

fn used_for(name: &str) -> &'static str {
    let found = USES.iter().find(|(point, _)| *point == name);
    found.map_or("Its records are kept.", |(_, words)| words)
}

fn shown(kept: &[RetiredPoint]) -> Vec<RetiredShown> {
    RETIRED
        .iter()
        .copied()
        .map(|name| {
            let found = kept.iter().find(|k| k.point == name);
            RetiredShown {
                name,
                first_asked_at: found.map(|k| k.first_at),
                last_asked_at: found.map(|k| k.last_at),
                records: found.map_or(0, |k| k.records),
                labelled: found.map_or(0, |k| k.labelled),
                question_sets: found.map_or_else(Vec::new, |k| k.question_sets.clone()),
                used_for: used_for(name),
            }
        })
        .collect()
}

pub async fn load(persist: &PersistHandle) -> Result<RetiredReport, PersistError> {
    let kept = crate::llm::decisions::store(persist)
        .retired_points(RETIRED)
        .await?;
    Ok(RetiredReport {
        points: shown(&kept),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_retired_name_is_listed_with_what_its_records_still_show() {
        let points = shown(&[]);
        assert_eq!(points.len(), RETIRED.len());
        assert_eq!(USES.len(), RETIRED.len());
        for point in points {
            assert!(point.used_for != "Its records are kept.", "{}", point.name);
            assert_eq!((point.records, point.last_asked_at), (0, None));
        }
    }
}
