use super::decide::{JevJudge, PairJev};
use super::reranked_tests::{judge, queued_pair};
use super::schema::{AdjudicatorVerdict, ProposerVerdict};
use super::{CandidateScope, RelationJudge, run_detection_on_model, run_detection_on_reranked};
use crate::lesson_proposer::decider_stub::{StubDecider, noul, pick, refusal};
use crate::llm::LlmError;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;
use std::sync::atomic::Ordering;

struct SilentJudge;

impl RelationJudge for SilentJudge {
    async fn propose(&self, _prompt: &str) -> Result<ProposerVerdict, LlmError> {
        Err(LlmError::Timeout)
    }

    async fn adjudicate(&self, _prompt: &str) -> Result<AdjudicatorVerdict, LlmError> {
        Err(LlmError::Timeout)
    }

    fn proposer_model(&self) -> &str {
        "stub/proposer"
    }

    fn adjudicator_model(&self) -> &str {
        "stub/adjudicator"
    }
}

async fn citing_pair(handle: &PersistHandle) -> anyhow::Result<(i64, i64, i64)> {
    let (project, a, b) = queued_pair(handle).await?;
    sqlx::query("UPDATE memory.lessons SET text = $2 WHERE id = $1")
        .bind(b)
        .bind(format!("Wait for the check to end, unlike in #{a}."))
        .execute(handle.pool())
        .await?;
    Ok((project, a, b))
}

async fn relations_from(handle: &PersistHandle, lesson: i64) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT k.code FROM memory.lesson_relations r
           JOIN memory.lesson_relation_kinds k ON k.id = r.kind_id
          WHERE r.from_lesson_id = $1",
    )
    .bind(lesson)
    .fetch_all(handle.pool())
    .await?)
}

async fn is_judged(handle: &PersistHandle, lesson_a: i64) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT judged_at IS NOT NULL FROM memory.lesson_pair_candidates WHERE lesson_a_id = $1",
    )
    .bind(lesson_a)
    .fetch_one(handle.pool())
    .await?)
}

fn pair_jev(decider: &StubDecider, handle: &PersistHandle) -> anyhow::Result<PairJev> {
    PairJev::new(Some(&decider.env(handle)?), 10).ok_or_else(|| anyhow::anyhow!("no pair decider"))
}

#[tokio::test]
async fn lesson_relation_no_model_answered_stays_open_until_a_later_run_answers()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let (project, a, b) = citing_pair(&handle).await?;
    let decider = StubDecider::failing().await;
    let jev = pair_jev(&decider, &handle)?;
    let judge = JevJudge {
        inner: &SilentJudge,
        jev: Some(&jev),
    };

    let report = run_detection_on_reranked(&handle, &judge, &[project], false).await?;

    assert_eq!(report.handled, vec![(a, b)]);
    assert!(report.detection.relations.is_empty());
    assert!(relations_from(&handle, b).await?.is_empty());
    assert!(!is_judged(&handle, a).await?);

    decider
        .now_answers(|key, _| match key {
            "cites" => noul(0.9),
            _ => pick("unrelated"),
        })
        .await;
    let report = run_detection_on_reranked(&handle, &judge, &[project], false).await?;

    assert_eq!(report.detection.relations.len(), 1);
    assert_eq!(relations_from(&handle, b).await?, vec!["supersedes"]);
    assert!(is_judged(&handle, a).await?);
    db.cleanup().await
}

#[tokio::test]
async fn lesson_relation_answered_by_the_other_models_is_judged_without_the_number_rule()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let (project, a, b) = citing_pair(&handle).await?;
    let decider = StubDecider::failing().await;
    let jev = pair_jev(&decider, &handle)?;
    let says_unrelated = judge();
    let judge = JevJudge {
        inner: &says_unrelated,
        jev: Some(&jev),
    };

    run_detection_on_reranked(&handle, &judge, &[project], false).await?;

    assert!(relations_from(&handle, b).await?.is_empty());
    assert!(is_judged(&handle, a).await?);
    db.cleanup().await
}

#[tokio::test]
async fn lesson_relation_switched_off_keeps_the_number_rule() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let (project, a, b) = citing_pair(&handle).await?;

    run_detection_on_reranked(&handle, &SilentJudge, &[project], false).await?;

    assert_eq!(relations_from(&handle, b).await?, vec!["supersedes"]);
    assert!(is_judged(&handle, a).await?);
    db.cleanup().await
}

#[tokio::test]
async fn lesson_relation_refused_for_one_pair_still_settles_the_other() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let (first_project, first, _) = queued_pair(&handle).await?;
    let (second_project, second, _) = queued_pair(&handle).await?;
    let decider = StubDecider::answering(move |_, state| {
        if state["lesson_a"]["id"] == first {
            refusal()
        } else {
            pick("unrelated")
        }
    })
    .await;
    let jev = pair_jev(&decider, &handle)?;
    let judge = JevJudge {
        inner: &SilentJudge,
        jev: Some(&jev),
    };

    run_detection_on_reranked(&handle, &judge, &[first_project, second_project], false).await?;

    assert!(!is_judged(&handle, first).await?);
    assert!(is_judged(&handle, second).await?);
    db.cleanup().await
}

#[tokio::test]
async fn lesson_relation_pair_with_a_number_is_judged_once_when_the_models_find_none()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let (project, a, b) = citing_pair(&handle).await?;
    sqlx::query("DELETE FROM memory.lesson_pair_candidates")
        .execute(handle.pool())
        .await?;
    let decider = StubDecider::failing().await;
    let jev = pair_jev(&decider, &handle)?;
    let says_unrelated = judge();
    let judge = JevJudge {
        inner: &says_unrelated,
        jev: Some(&jev),
    };
    let scope = CandidateScope {
        model: "test",
        distance_threshold: 0.2,
    };

    let silent = JevJudge {
        inner: &SilentJudge,
        jev: Some(&jev),
    };
    run_detection_on_model(&handle, &silent, scope, &[project], false, &[]).await?;
    let first = run_detection_on_model(&handle, &judge, scope, &[project], false, &[]).await?;
    let second = run_detection_on_model(&handle, &judge, scope, &[project], false, &[]).await?;

    assert_eq!(first.candidate_pairs_considered, 1);
    assert_eq!(second.candidate_pairs_considered, 0);
    assert_eq!(says_unrelated.proposals.load(Ordering::SeqCst), 1);
    assert!(relations_from(&handle, b).await?.is_empty());
    assert!(is_judged(&handle, a).await?);
    db.cleanup().await
}
