use chrono::{Duration, Utc};

use super::{
    Fixture, OTHER_SESSION, PROJECT, SESSION, create_test_lesson, fixture, general_search,
    no_evidence, seed_verdict, unit_embedding,
};
use crate::lesson_cache::{LessonAudience, SessionAudience};
use crate::lesson_proposer::prompt::ProposedLesson;
use crate::store::persistence::lessons::proposals::queue::SavedProposal;
use crate::store::persistence::lessons::proposals::{
    CorrectionCandidate, NewCandidateLesson, ProposalSource,
};
use crate::store::persistence::lessons::write_time::NeighbourSearch;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

#[path = "proposals_withdrawn_tests.rs"]
mod withdrawn;

const REVIEWER: &str = "temet_work:reviewer";
const WORDS: &str = "why are you as a reviewer rerunning tests";

struct Said {
    launcher: &'static str,
    launched_for: serde_json::Value,
    kind: &'static str,
    probability: f32,
}

fn stage_correction() -> Said {
    Said {
        launcher: "temet_work",
        launched_for: serde_json::json!({"stage": "review", "role": "reviewer"}),
        kind: "stage_correction",
        probability: 0.62,
    }
}

async fn interject(fx: &Fixture, said: Said) -> anyhow::Result<i64> {
    let pool = fx.handle.pool();
    let session: i64 = sqlx::query_scalar(
        "UPDATE memory.operator_turns
            SET user_prompt = 'TemeT: review it', final_assistant_text = 'I ran the tests'
          WHERE id = $1 RETURNING session_id",
    )
    .bind(fx.turn_id)
    .fetch_one(pool)
    .await?;
    sqlx::query(
        "UPDATE sessions.sessions
            SET launcher = $2, launcher_rule = 'temet_cwd', launched_for = $3 WHERE id = $1",
    )
    .bind(session)
    .bind(said.launcher)
    .bind(said.launched_for)
    .execute(pool)
    .await?;
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.interjections
                (session_id, request_id, text, kind, probability, classified_at)
         SELECT $1, max(id), $2, $3, $4, now() FROM requests.requests WHERE session_id = $1
         RETURNING id",
    )
    .bind(session)
    .bind(WORDS)
    .bind(said.kind)
    .bind(said.probability)
    .fetch_one(pool)
    .await?)
}

async fn candidates(fx: &Fixture) -> anyhow::Result<Vec<CorrectionCandidate>> {
    Ok(fx
        .handle
        .lessons()
        .select_interjection_candidates(Utc::now() - Duration::days(1), 10)
        .await?)
}

async fn stage_lesson(fx: &Fixture, source: ProposalSource, text: &str) -> anyhow::Result<i64> {
    let similar = serde_json::json!([]);
    let mut evidence = no_evidence(fx.verdict_id, fx.turn_id, &similar);
    evidence.source = source;
    let embedding = unit_embedding();
    let session: i64 =
        sqlx::query_scalar("SELECT session_id FROM memory.operator_turns WHERE id = $1")
            .bind(fx.turn_id)
            .fetch_one(fx.handle.pool())
            .await?;
    fx.handle
        .lessons()
        .create_candidate_lesson(
            NewCandidateLesson {
                from_finds: None,
                kind: "correction",
                text,
                source_turn_id: fx.turn_id,
                session_db_id: session,
                request_id: None,
                embedding: &embedding,
                embedding_model: "test-embedder",
                shape: None,
                relations: &[],
                placement: None,
            },
            evidence,
        )
        .await?
        .ok_or_else(|| anyhow::anyhow!("the session has no project"))
}

fn saved(candidate: CorrectionCandidate) -> SavedProposal {
    SavedProposal {
        candidate,
        proposed: ProposedLesson {
            rule: "Do not rerun the tests in a review.".to_owned(),
            kind: "correction".to_owned(),
            generalises: true,
            reason: "it says how the stage works".to_owned(),
        },
        similar: serde_json::json!([]),
        model: "test-model".to_owned(),
        cost_usd: None,
        generation_id: None,
    }
}

#[tokio::test]
async fn a_stage_correction_is_a_candidate_about_the_turn_it_corrects() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let interjection = interject(&fx, stage_correction()).await?;
    let found = candidates(&fx).await?;
    assert_eq!(found.len(), 1);
    let candidate = &found[0];
    assert_eq!(
        candidate.source,
        ProposalSource::Interjection {
            id: interjection,
            stage_role: REVIEWER.to_owned()
        }
    );
    assert_eq!(candidate.operator_turn_id, fx.turn_id);
    assert_eq!(candidate.user_prompt.as_deref(), Some("TemeT: review it"));
    assert_eq!(
        candidate.final_assistant_text.as_deref(),
        Some("I ran the tests")
    );
    assert_eq!(candidate.correcting_message.as_deref(), Some(WORDS));
    assert!(candidate.is_confident(0.7), "its own floor already passed");
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn an_interjection_that_corrects_no_stage_is_no_candidate() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let left_out = [
        Said {
            kind: "progress",
            ..stage_correction()
        },
        Said {
            probability: 0.59,
            ..stage_correction()
        },
        Said {
            launcher: "person",
            ..stage_correction()
        },
        Said {
            launched_for: serde_json::json!({"issue": "temet-ai/mike#1", "stage": " "}),
            ..stage_correction()
        },
    ];
    for said in left_out {
        interject(&fx, said).await?;
        assert_eq!(candidates(&fx).await?, vec![]);
        sqlx::query("DELETE FROM memory.interjections")
            .execute(fx.handle.pool())
            .await?;
    }
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn a_saved_interjection_is_not_taken_again_and_waits_for_its_embedding() -> anyhow::Result<()>
{
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    interject(&fx, stage_correction()).await?;
    let candidate = candidates(&fx).await?.remove(0);
    let lessons = fx.handle.lessons();
    lessons
        .save_lesson_proposal(&saved(candidate.clone()))
        .await?;
    lessons
        .save_lesson_proposal(&saved(candidate.clone()))
        .await?;
    assert_eq!(candidates(&fx).await?, vec![]);
    let pending = lessons.pending_lesson_proposals(10).await?;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].candidate, candidate);
    lessons.touch_lesson_proposal(&candidate.source).await?;
    assert!(lessons.pending_lesson_proposals(10).await?.is_empty());

    let text = "Do not rerun the tests in a review.";
    let lesson = stage_lesson(&fx, candidate.source, text).await?;
    let status: String = sqlx::query_scalar("SELECT status FROM memory.lesson_proposal_jobs")
        .fetch_one(fx.handle.pool())
        .await?;
    assert_eq!(status, "applied");
    let card = lessons
        .get_lesson_candidate(lesson)
        .await?
        .ok_or_else(|| anyhow::anyhow!("the proposed lesson was not read"))?;
    assert_eq!(card.correcting_message.as_deref(), Some(WORDS));
    fx.db.cleanup().await?;
    Ok(())
}

async fn place(fx: &Fixture, project: &str) -> anyhow::Result<()> {
    fx.handle
        .assign_session_project(SESSION.parse()?, project)
        .await
        .map_err(|error| anyhow::anyhow!("{error:?}"))?;
    Ok(())
}

#[tokio::test]
async fn an_interjection_in_a_session_without_a_project_waits_for_one() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    interject(&fx, stage_correction()).await?;
    let candidate = candidates(&fx).await?.remove(0);
    place(&fx, "(no project)").await?;
    assert_eq!(candidates(&fx).await?, vec![]);
    let lessons = fx.handle.lessons();
    lessons
        .save_lesson_proposal(&saved(candidate.clone()))
        .await?;
    assert!(lessons.pending_lesson_proposals(10).await?.is_empty());
    place(&fx, PROJECT).await?;
    let pending = lessons.pending_lesson_proposals(10).await?;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].candidate, candidate);
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn a_stage_role_lesson_is_kept_apart_from_general_lessons() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let general = create_test_lesson(&fx, "Do not rerun the tests.").await?;
    interject(&fx, stage_correction()).await?;
    let source = candidates(&fx).await?.remove(0).source;
    let staged = stage_lesson(&fx, source, "Do not rerun the tests in a review.").await?;
    let embedding = unit_embedding();
    let near = |stage_role| {
        let search = NeighbourSearch {
            stage_role,
            ..general_search(fx.project_id, &embedding)
        };
        let lessons = fx.handle.lessons();
        async move {
            let found = lessons.find_lesson_neighbours(search).await?;
            anyhow::Ok(found.into_iter().map(|near| near.id).collect::<Vec<_>>())
        }
    };
    assert_eq!(near(None).await?, vec![general]);
    assert_eq!(near(Some(REVIEWER)).await?, vec![staged]);
    assert_eq!(near(Some("temet_work:builder")).await?, Vec::<i64>::new());

    let undecided = fx
        .handle
        .lessons()
        .lessons_without_audience(10, &[])
        .await?;
    assert_eq!(
        undecided.iter().map(|lesson| lesson.id).collect::<Vec<_>>(),
        vec![general]
    );
    let role: (Option<String>, Option<String>) =
        sqlx::query_as("SELECT audience, audience_role FROM memory.lessons WHERE id = $1")
            .bind(staged)
            .fetch_one(fx.handle.pool())
            .await?;
    assert_eq!(
        role,
        (Some("stage_role".to_owned()), Some(REVIEWER.to_owned()))
    );

    for lesson in [general, staged] {
        fx.handle
            .lessons()
            .approve_lesson_candidate(lesson, None, "judge")
            .await?;
    }
    let cached = crate::lesson_worker::snapshot::load_changed_lessons(&fx.handle, None)
        .await?
        .ok_or_else(|| anyhow::anyhow!("the lessons were not read"))?;
    let lesson = cached.by_project[&fx.project_id]
        .iter()
        .find(|lesson| lesson.id == staged)
        .ok_or_else(|| anyhow::anyhow!("the stage lesson was not read"))?;
    assert_eq!(
        lesson.audience,
        Some(LessonAudience::StageRole(REVIEWER.to_owned()))
    );
    assert!(!SessionAudience::Operator.admits(lesson));
    assert!(!SessionAudience::Unattended.admits(lesson));
    fx.db.cleanup().await?;
    Ok(())
}

async fn operator_says(
    fx: &Fixture,
    interjection: i64,
    (axis, answer): (&str, &str),
    typed_in: i64,
) -> anyhow::Result<()> {
    let check: i64 = sqlx::query_scalar(
        "WITH due AS (
             INSERT INTO decisions.opportunities
                    (id, point, variant, subject_key, group_key, eligibility, session_id,
                     request_id, first_asked_at, known_until)
             SELECT gen_random_uuid(), 'correction_classifier',
                    'correction_classifier_interjection_v3', 'request:' || i.request_id,
                    'session:' || i.session_id, 'eligible', i.session_id, i.request_id, now(), now()
               FROM memory.interjections i WHERE i.id = $1
             RETURNING id
         ), facts AS (
             INSERT INTO decisions.snapshots (opportunity_id, state_hash) SELECT id, 'x' FROM due
         ), item AS (
             INSERT INTO decisions.items
                    (opportunity_id, question_key, axis, item_key, position, target_type)
             SELECT id, $2, $2, 'interjection', 0, 'choice' FROM due
             RETURNING id
         )
         INSERT INTO decisions.blind_checks
                (item_id, session_id, offered, stratum, chance, drawn_at, opened_at)
         SELECT item.id, t.session_id,
                decisions.blind_offer(
                    jsonb_build_object('type', 'choice', 'criteria', jsonb_build_object($3::text, '')), NULL),
                'confident', 1, t.created_at - interval '2 minutes', t.created_at - interval '1 minute'
           FROM item CROSS JOIN memory.operator_turns t
          WHERE t.id = $4
         RETURNING id",
    )
    .bind(interjection)
    .bind(axis)
    .bind(answer)
    .bind(typed_in)
    .fetch_one(fx.handle.pool())
    .await?;
    sqlx::query(
        "WITH typed AS (
             UPDATE memory.operator_turns SET user_prompt = 'blind check ' || $1::bigint || ': ' || $2::text
              WHERE id = $3
             RETURNING id, created_at
         )
         UPDATE decisions.blind_checks b
            SET answered_at = now(), said_at = t.created_at, answer = $2,
                proof = 'check:' || b.id || '/turn:' || t.id
           FROM typed t
          WHERE b.id = $1",
    )
    .bind(check)
    .bind(answer)
    .bind(typed_in)
    .execute(fx.handle.pool())
    .await?;
    Ok(())
}

async fn the_words_are(fx: &Fixture, opened_by: &str) -> anyhow::Result<()> {
    words_of(fx, fx.turn_id, opened_by).await
}

async fn words_of(fx: &Fixture, turn: i64, opened_by: &str) -> anyhow::Result<()> {
    sqlx::query("UPDATE memory.operator_turns SET opened_by = $2 WHERE id = $1")
        .bind(turn)
        .bind(opened_by)
        .execute(fx.handle.pool())
        .await?;
    sqlx::query(
        "UPDATE sessions.sessions SET launcher = NULL, launched_for = NULL, kind = 'interactive'
          WHERE id = (SELECT session_id FROM memory.operator_turns WHERE id = $1)",
    )
    .bind(turn)
    .execute(fx.handle.pool())
    .await?;
    Ok(())
}

async fn state_of(fx: &Fixture, lesson: i64) -> anyhow::Result<(String, Option<String>)> {
    Ok(sqlx::query_as(
        "SELECT s.code, r.code
           FROM memory.lessons l
           JOIN memory.lesson_stages s ON s.id = l.stage_id
           LEFT JOIN memory.lesson_archived_reasons r ON r.id = l.archived_reason_id
          WHERE l.id = $1",
    )
    .bind(lesson)
    .fetch_one(fx.handle.pool())
    .await?)
}

#[tokio::test]
async fn a_pending_suggestion_waits_while_the_operator_refutes_it_and_comes_back_after()
-> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let interjection = interject(&fx, stage_correction()).await?;
    let candidate = candidates(&fx).await?.remove(0);
    let lessons = fx.handle.lessons();
    lessons.save_lesson_proposal(&saved(candidate)).await?;
    the_words_are(&fx, "operator").await?;
    let refuted = ("interjection_kind", "instruction");
    operator_says(&fx, interjection, refuted, fx.turn_id).await?;
    assert!(lessons.pending_lesson_proposals(10).await?.is_empty());
    the_words_are(&fx, "launcher").await?;
    assert_eq!(
        lessons.pending_lesson_proposals(10).await?.len(),
        1,
        "words a program typed refute nothing"
    );
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn a_message_the_operator_calls_a_stage_correction_becomes_a_candidate() -> anyhow::Result<()>
{
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let missed = Said {
        kind: "progress",
        ..stage_correction()
    };
    let interjection = interject(&fx, missed).await?;
    assert_eq!(candidates(&fx).await?, vec![]);
    let picked = ("interjection_kind", "stage_correction");
    let project = fx.project_id;
    let typed = seed_verdict(&fx.handle, OTHER_SESSION, project, 0.9, "resolved", true).await?;
    operator_says(&fx, interjection, picked, typed.turn_id).await?;
    words_of(&fx, typed.turn_id, "launcher").await?;
    assert_eq!(candidates(&fx).await?, vec![], "no person typed that");
    words_of(&fx, typed.turn_id, "operator").await?;
    assert_eq!(candidates(&fx).await?.len(), 1);
    fx.db.cleanup().await?;
    Ok(())
}
