use super::detection::detect_one_pair;
use super::{
    DetectionReport, LessonRelationsError, PAIRS_PER_MARK, PairOutcome, RelationJudge,
    debug_assert_relation_invariants,
};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

pub const RERANKED_PAIR_LIMIT: usize = 100;
const UNANSWERED_PAIR_LIMIT: usize = 100;
const PAIRS_READ: i64 = (RERANKED_PAIR_LIMIT + UNANSWERED_PAIR_LIMIT) as i64;

#[derive(Debug, Clone, Default)]
pub struct RerankedDetectionReport {
    pub detection: DetectionReport,
    pub handled: Vec<(i64, i64)>,
}

pub async fn run_detection_on_reranked(
    persist: &PersistHandle,
    judge: &impl RelationJudge,
    project_ids: &[i64],
    dry_run: bool,
) -> Result<RerankedDetectionReport, LessonRelationsError> {
    let mut report = RerankedDetectionReport::default();
    let pairs = persist
        .lessons()
        .unjudged_lesson_pairs(project_ids, PAIRS_READ)
        .await?;
    let mut answered = 0;
    let mut unmarked = Vec::new();
    for pair in &pairs {
        let unanswered = report.handled.len() - answered;
        if answered >= RERANKED_PAIR_LIMIT || unanswered >= UNANSWERED_PAIR_LIMIT {
            break;
        }
        let ids = (pair.lesson_a_id, pair.lesson_b_id);
        report.handled.push(ids);
        match detect_one_pair(persist, judge, pair, dry_run).await? {
            PairOutcome::Unanswered => continue,
            PairOutcome::NoRelation => {}
            PairOutcome::Related(detected) => {
                debug_assert_relation_invariants(&detected);
                report.detection.relations.push(detected);
            }
        }
        answered += 1;
        unmarked.push(ids);
        if unmarked.len() >= PAIRS_PER_MARK {
            mark(persist, &mut unmarked, dry_run).await?;
        }
    }
    mark(persist, &mut unmarked, dry_run).await?;
    report.detection.candidate_pairs_considered = report.handled.len();
    Ok(report)
}

async fn mark(
    persist: &PersistHandle,
    answered: &mut Vec<(i64, i64)>,
    dry_run: bool,
) -> Result<(), LessonRelationsError> {
    if !dry_run {
        persist.lessons().mark_lesson_pairs_judged(answered).await?;
    }
    answered.clear();
    Ok(())
}
