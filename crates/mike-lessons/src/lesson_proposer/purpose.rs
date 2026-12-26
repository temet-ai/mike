use crate::store::persistence::lessons_repo::LessonsPersist as _;
use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::ProposerDeps;
use crate::store::persistence::PersistError;
use crate::store::persistence::lessons::placement::SkillPurpose;
use crate::store::persistence::lessons::topic_merges::{Applied, NearTopicPair, PlannedMerge};

const FILLER_WORDS: [&str; 10] = [
    "the", "a", "an", "of", "and", "for", "to", "in", "on", "with",
];
const MIN_SHARED_WORDS: usize = 2;
pub const NEAR_IN_MEANING: f64 = 0.25;

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct PurposeReport {
    pub merged_topics: u64,
    pub moved_lessons: u64,
    pub suggested_merges: u64,
}

pub const SAME_NAME: &str = "same_name";
pub const SHARED_WORDS: &str = "shared_words";
pub const MEANING: &str = "meaning";

pub(crate) fn stem(word: &str) -> String {
    let chars = word.chars().count();
    if chars > 5 && word.ends_with("ing") {
        return word[..word.len() - 3].to_owned();
    }
    if chars > 4 && word.ends_with("ed") {
        return word[..word.len() - 2].to_owned();
    }
    if chars > 3 && word.ends_with('s') && !word.ends_with("ss") {
        return word[..word.len() - 1].to_owned();
    }
    word.to_owned()
}

pub(crate) fn words(topic: &str) -> BTreeSet<String> {
    topic
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(str::to_lowercase)
        .filter(|word| !word.is_empty() && !FILLER_WORDS.contains(&word.as_str()))
        .map(|word| stem(&word))
        .collect()
}

pub fn same_purpose(first: &str, second: &str) -> bool {
    let (a, b) = (words(first), words(second));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    let shared = a.intersection(&b).count();
    shared >= MIN_SHARED_WORDS && shared * 4 >= a.len().min(b.len()) * 3
}

pub fn shares_a_word(first: &str, second: &str) -> bool {
    !words(first).is_disjoint(&words(second))
}

pub fn sorted_by_project(purposes: &[SkillPurpose]) -> BTreeMap<i64, Vec<&SkillPurpose>> {
    let mut by_project: BTreeMap<i64, Vec<&SkillPurpose>> = BTreeMap::new();
    for purpose in purposes {
        by_project
            .entry(purpose.project_id)
            .or_default()
            .push(purpose);
    }
    for topics in by_project.values_mut() {
        topics.sort_by(|a, b| {
            b.shipped
                .cmp(&a.shipped)
                .then(b.lessons.cmp(&a.lessons))
                .then(a.topic.cmp(&b.topic))
        });
    }
    by_project
}

pub fn by_the_words(from: &str, to: &str) -> PlannedMerge {
    PlannedMerge {
        from: from.to_owned(),
        to: to.to_owned(),
        found_by: SHARED_WORDS,
        probability: None,
        attempt_id: None,
        sure: true,
    }
}

pub type KeptApart = BTreeSet<(i64, String, String)>;

pub fn kept_apart(apart: &KeptApart, project: i64, one: &str, other: &str) -> bool {
    apart.contains(&(project, one.to_owned(), other.to_owned()))
}

pub fn plan_moves(
    purposes: &[SkillPurpose],
    apart: &KeptApart,
) -> BTreeMap<i64, Vec<PlannedMerge>> {
    let mut plan = BTreeMap::new();
    for (project_id, topics) in sorted_by_project(purposes) {
        let mut survivors: Vec<&str> = Vec::new();
        let mut moves = Vec::new();
        for topic in topics {
            match survivors.iter().find(|survivor| {
                same_purpose(survivor, &topic.topic)
                    && !kept_apart(apart, project_id, survivor, &topic.topic)
            }) {
                Some(survivor) => moves.push(by_the_words(&topic.topic, survivor)),
                None => survivors.push(&topic.topic),
            }
        }
        if !moves.is_empty() {
            plan.insert(project_id, moves);
        }
    }
    plan
}

fn log_read_failed(error: &PersistError) {
    tracing::warn!(%error, "lesson_proposer: purpose pass could not read skill topics");
}

fn log_merged(project_id: i64, applied: Applied) {
    tracing::info!(
        project_id,
        merged = applied.merged,
        moved = applied.moved,
        suggested = applied.suggested,
        "lesson_proposer: skill topics with the same purpose merged"
    );
}

fn log_merge_failed(project_id: i64, error: &PersistError) {
    tracing::warn!(%error, project_id, "lesson_proposer: purpose merge failed");
}

async fn merge_project(
    deps: &ProposerDeps<'_>,
    project_id: i64,
    moves: &[PlannedMerge],
    report: &mut PurposeReport,
) {
    match deps
        .persist
        .lessons()
        .apply_topic_merges(project_id, moves)
        .await
    {
        Ok(applied) => {
            report.merged_topics += applied.merged;
            report.moved_lessons += applied.moved;
            report.suggested_merges += applied.suggested;
            log_merged(project_id, applied);
        }
        Err(error) => log_merge_failed(project_id, &error),
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Known {
    pub apart: KeptApart,
    pub near: Vec<NearTopicPair>,
}

impl Known {
    async fn load(deps: &ProposerDeps<'_>) -> Result<Self, PersistError> {
        let lessons = deps.persist.lessons();
        Ok(Self {
            apart: lessons.topics_kept_apart().await?,
            near: lessons.near_topic_pairs(NEAR_IN_MEANING).await?,
        })
    }

    pub fn distance(&self, project: i64, one: &str, other: &str) -> Option<f64> {
        self.near
            .iter()
            .find(|pair| {
                pair.project_id == project
                    && ((pair.one == one && pair.other == other)
                        || (pair.one == other && pair.other == one))
            })
            .map(|pair| pair.distance)
    }
}

fn log_lessons_held() {
    tracing::info!(
        "lesson_proposer: another run holds the lessons; the topics merge at the next tick"
    );
}

async fn planned(
    deps: &ProposerDeps<'_>,
) -> Result<BTreeMap<i64, Vec<PlannedMerge>>, PersistError> {
    let purposes = deps.persist.lessons().skill_purposes().await?;
    let known = Known::load(deps).await?;
    Ok(super::purpose_pick::plan_moves(deps.decisions, &purposes, &known).await)
}

pub async fn run_pass(deps: &ProposerDeps<'_>) -> PurposeReport {
    let mut report = PurposeReport::default();
    let plan = planned(deps).await.unwrap_or_else(|error| {
        log_read_failed(&error);
        BTreeMap::new()
    });
    if plan.is_empty() {
        return report;
    }
    let Ok(Some(lock)) = super::worker_lock::take(deps.persist).await else {
        log_lessons_held();
        return report;
    };
    for (project_id, moves) in plan {
        merge_project(deps, project_id, &moves, &mut report).await;
    }
    super::worker_lock::give_up(lock).await;
    report
}

#[cfg(test)]
#[path = "purpose_tests.rs"]
mod tests;
