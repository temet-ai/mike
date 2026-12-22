use serde_json::json;

use super::allowance::{
    allowance, clear_queue, client, consumed, executor, limiter, propose, queue,
};
use super::{Fixture, PROJECT, SESSION, fixture, unit_embedding};
use crate::lesson_proposer::placement::Placement;
use crate::lesson_proposer::relate::{WriteAction, WriteTimeVerdict};
use crate::lesson_proposer::{
    ProposedLesson, ProposerSettings, WriteOutcome, dedupe::Embedded, write,
};
use crate::store::persistence::eval_repo::EvalPersist as _;
use crate::store::persistence::lessons::proposals::CorrectionCandidate;
use crate::store::persistence::lessons::proposals::queue::SavedProposal;
use crate::store::persistence::lessons::write_time::PlannedRelation;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::scoped_work::inputs::Completion;
use crate::store::persistence::test_support::seed_project;

const SENTINEL: &str = "(no project)";
const OTHER_PROJECT: &str = "w-lesson-proposals-other";

async fn place(fx: &Fixture, project: &str) -> anyhow::Result<()> {
    fx.handle
        .assign_session_project(SESSION.parse()?, project)
        .await
        .map_err(|error| anyhow::anyhow!("{error:?}"))?;
    Ok(())
}

async fn selected(fx: &Fixture) -> anyhow::Result<Vec<CorrectionCandidate>> {
    let since = chrono::Utc::now() - chrono::Duration::days(1);
    Ok(fx
        .handle
        .lessons()
        .select_correction_candidates(since, 10)
        .await?)
}

async fn saved(fx: &Fixture) -> anyhow::Result<SavedProposal> {
    let Some(candidate) = selected(fx).await?.pop() else {
        anyhow::bail!("the correction was not selected");
    };
    let saved = SavedProposal {
        candidate,
        proposed: ProposedLesson {
            rule: "Verify command exit status before claiming success".to_owned(),
            kind: "correction".to_owned(),
            generalises: true,
            reason: "reusable".to_owned(),
        },
        similar: json!([]),
        model: "test-model".to_owned(),
        cost_usd: None,
        generation_id: None,
    };
    fx.handle.lessons().save_lesson_proposal(&saved).await?;
    Ok(saved)
}

async fn write(
    fx: &Fixture,
    saved: &SavedProposal,
    verdict: Option<&WriteTimeVerdict>,
) -> anyhow::Result<WriteOutcome> {
    let embedded = Embedded {
        vector: unit_embedding(),
        model: "test-embedding".to_owned(),
    };
    let decision = write::Decision {
        prod: false,
        candidate: &saved.candidate,
        proposed: &saved.proposed,
        embedding: Some(&embedded),
        verdict,
        model: &saved.model,
        cost_usd: None,
        generation_id: None,
        similar: &saved.similar,
    };
    Ok(write::decide_and_write(&fx.handle, &ProposerSettings::default(), &decision).await?)
}

async fn session_lesson_projects(fx: &Fixture) -> anyhow::Result<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT l.project_id FROM memory.lessons l JOIN sessions.sessions s ON s.id = l.session_id
          WHERE s.session_uuid = $1::text::uuid ORDER BY l.id",
    )
    .bind(SESSION)
    .fetch_all(fx.handle.pool())
    .await?)
}

async fn job_status(fx: &Fixture) -> anyhow::Result<(String, i32)> {
    Ok(sqlx::query_as(
        "SELECT status, retry_count FROM memory.lesson_proposal_jobs WHERE verdict_id = $1",
    )
    .bind(fx.verdict_id)
    .fetch_one(fx.handle.pool())
    .await?)
}

async fn operator_lesson(fx: &Fixture) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.lessons (project_id, kind_id, text, stage_id)
         SELECT $1, k.id, 'Read the exit status', s.id
           FROM memory.lesson_kinds k, memory.lesson_stages s
          WHERE k.code = 'correction' AND s.code = 'daily' RETURNING id",
    )
    .bind(fx.project_id)
    .fetch_one(fx.handle.pool())
    .await?)
}

fn verdict(action: WriteAction, target: i64) -> WriteTimeVerdict {
    WriteTimeVerdict {
        action,
        relations: vec![PlannedRelation {
            to_lesson_id: target,
            kind: "recurs".to_owned(),
            distance: 0.05,
            rationale: "the same rule".to_owned(),
            evidence: json!({}),
        }],
        notes: Vec::new(),
        placement: Placement::memory("a fact"),
    }
}

#[tokio::test]
async fn sentinel_session_verdict_is_selected_after_the_session_moves() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    place(&fx, SENTINEL).await?;
    assert_eq!(selected(&fx).await?, Vec::new());

    place(&fx, PROJECT).await?;
    let saved = saved(&fx).await?;
    assert_eq!(saved.candidate.verdict_id, fx.verdict_id);
    let outcome = write(&fx, &saved, None).await?;
    assert!(
        matches!(outcome, WriteOutcome::Created { .. }),
        "{outcome:?}"
    );
    assert_eq!(session_lesson_projects(&fx).await?, vec![fx.project_id]);
    fx.db.cleanup().await
}

#[tokio::test]
async fn a_deferred_correction_is_queued_again_when_its_session_is_placed() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let db = &fx.handle;
    place(&fx, SENTINEL).await?;
    clear_queue(db).await?;
    queue(db, SESSION, fx.verdict_id).await?;
    let machine = executor(db).await?;
    let Some(job) = db.eval().claim_proposal(machine, allowance(40)).await? else {
        anyhow::bail!("the queued correction was not claimed");
    };
    let done = propose(db, &job, &client(limiter())?).await;
    assert!(matches!(done, Completion::Empty), "{done:?}");
    assert!(job.finish(db, done).await?);
    assert_eq!(consumed(db).await?, 0);
    let nothing = db.eval().claim_proposal(machine, allowance(40)).await?;
    assert!(nothing.is_none());

    place(&fx, PROJECT).await?;
    let Some(again) = db.eval().claim_proposal(machine, allowance(40)).await? else {
        anyhow::bail!("placing the session did not queue its correction");
    };
    assert_eq!(again.source_id, fx.verdict_id);
    fx.db.cleanup().await
}

#[tokio::test]
async fn candidate_lesson_takes_the_sessions_current_project() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let other = seed_project(fx.handle.pool(), OTHER_PROJECT).await?;
    let saved = saved(&fx).await?;
    assert_eq!(saved.candidate.project_id, fx.project_id);

    place(&fx, OTHER_PROJECT).await?;
    let pending = fx.handle.lessons().pending_lesson_proposals(10).await?;
    write(&fx, &saved, None).await?;
    assert_eq!(session_lesson_projects(&fx).await?, vec![other]);
    let compared_in: Vec<i64> = pending.iter().map(|p| p.candidate.project_id).collect();
    assert_eq!(compared_in, vec![other]);
    assert_eq!(job_status(&fx).await?, ("applied".to_owned(), 0));
    fx.db.cleanup().await
}

#[tokio::test]
async fn candidate_on_a_sentinel_session_writes_no_lesson_and_waits() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let saved = saved(&fx).await?;
    let target = operator_lesson(&fx).await?;
    place(&fx, SENTINEL).await?;

    let pending = fx.handle.lessons().pending_lesson_proposals(10).await?;
    let covered_by = "a standing rule".to_owned();
    let skip = verdict(WriteAction::Skip { target }, target);
    let discard = verdict(WriteAction::Discard { covered_by }, target);
    for verdict in [None, Some(&skip), Some(&discard)] {
        let outcome = write(&fx, &saved, verdict).await?;
        assert_eq!(outcome, WriteOutcome::SessionHasNoProject);
        assert_eq!(session_lesson_projects(&fx).await?, Vec::<i64>::new());
        assert_eq!(fx.handle.lessons().count_lesson_evidence(target).await?, 0);
        assert_eq!(job_status(&fx).await?, ("awaiting_embedding".to_owned(), 0));
    }
    assert_eq!(pending.len(), 0);

    place(&fx, PROJECT).await?;
    let pending = fx.handle.lessons().pending_lesson_proposals(10).await?;
    assert_eq!(pending.len(), 1);
    fx.db.cleanup().await
}
