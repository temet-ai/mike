use super::ProposerDeps;
use super::relate::{self, Relation};
use crate::store::persistence::lessons::shape::ShapeWork;
use crate::store::persistence::lessons::shape_apply::RewrittenRule;
use crate::store::persistence::lessons::write_time::NeighbourSearch;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

pub struct TwinDecision {
    pub lesson_id: i64,
    pub relation: Relation,
    pub reason: String,
}

async fn twin_decisions(
    deps: &ProposerDeps<'_>,
    work: &ShapeWork,
    rule: &RewrittenRule,
) -> Vec<TwinDecision> {
    let (Some(project_id), Some(embedding)) = (work.project_id, rule.embedding.as_ref()) else {
        return Vec::new();
    };
    let neighbours: Vec<_> = deps
        .persist
        .lessons()
        .find_lesson_neighbours(NeighbourSearch {
            project_id,
            embedding: &embedding.vector,
            embedding_model: &embedding.model,
            stage_role: work.audience_role.as_deref(),
            max_distance: relate::NEIGHBOUR_MAX_DISTANCE,
            limit: relate::NEIGHBOUR_LIMIT,
        })
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.id != work.lesson_id)
        .collect();
    if neighbours.is_empty() {
        return Vec::new();
    }
    let daily_limit = deps
        .settings
        .quiet
        .effective_limit(deps.persist, deps.settings.max_per_day)
        .await;
    if !deps
        .persist
        .lessons()
        .reserve_lesson_proposer_call(daily_limit)
        .await
        .unwrap_or(false)
    {
        return Vec::new();
    }
    match relate::call(
        deps.llm,
        &deps.settings.prompts.relate,
        &rule.text,
        &neighbours,
        &[],
        deps.settings.max_chars,
    )
    .await
    {
        Ok((answer, _usage)) => answer
            .decisions
            .into_iter()
            .filter(|d| neighbours.iter().any(|n| n.id == d.lesson_id))
            .map(|d| TwinDecision {
                lesson_id: d.lesson_id,
                relation: d.decision,
                reason: d.reason,
            })
            .collect(),
        Err(error) => {
            tracing::debug!(lesson_id = work.lesson_id, %error, "shape pass: the twin comparison did not answer; the rule is stored");
            Vec::new()
        }
    }
}

pub fn kept_after_comparison(
    rules: Vec<RewrittenRule>,
    decisions: &[Vec<TwinDecision>],
) -> (Vec<RewrittenRule>, Vec<String>) {
    let mut kept = Vec::new();
    let mut notes = Vec::new();
    for (index, rule) in rules.into_iter().enumerate() {
        let repeats = decisions
            .get(index)
            .and_then(|d| d.iter().find(|d| d.relation == Relation::Skip));
        match repeats {
            Some(twin) => notes.push(format!(
                "rule {} not stored, it repeats lesson {}: {}",
                index + 1,
                twin.lesson_id,
                twin.reason.trim()
            )),
            None => kept.push(rule),
        }
    }
    (kept, notes)
}

pub(super) async fn compared(
    deps: &ProposerDeps<'_>,
    work: &ShapeWork,
    rules: Vec<RewrittenRule>,
) -> (Vec<RewrittenRule>, Vec<String>) {
    let mut decisions = Vec::with_capacity(rules.len());
    for rule in &rules {
        decisions.push(twin_decisions(deps, work, rule).await);
    }
    kept_after_comparison(rules, &decisions)
}
