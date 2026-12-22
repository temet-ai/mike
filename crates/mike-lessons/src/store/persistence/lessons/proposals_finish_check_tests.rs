use chrono::{DateTime, Duration, Utc};

use super::{
    Fixture, OTHER_SESSION, SESSION, create_test_lesson, fixture, seed_turn_facts, test_support,
    unit_embedding,
};
use crate::lesson_proposer::prompt::ProposedLesson;
use crate::store::persistence::lessons::proposals::finish_checks::{FindSearch, WaitingFind};
use crate::store::persistence::lessons::proposals::queue::SavedProposal;
use crate::store::persistence::lessons::proposals::{CorrectionCandidate, ProposalSource};
use crate::store::persistence::lessons_repo::LessonsPersist as _;

const MISSING: &str = "One thing was missing: the guide still names the old button.";
const MODEL: &str = "test-embedder";

fn yesterday() -> DateTime<Utc> {
    Utc::now() - Duration::days(1)
}

async fn says(pool: &sqlx::PgPool, turn: i64, answer: &str) -> anyhow::Result<()> {
    sqlx::query(
        "WITH spoke AS (
             UPDATE requests.requests r SET operator_turn_id = t.id
               FROM memory.operator_turns t WHERE t.id = $1 AND r.id = t.start_request_id
             RETURNING r.id, r.session_id)
         INSERT INTO responses.stream_blocks (request_id, session_id, seq_ord, content,
                                              byte_size, content_sha256, block_type_id)
         SELECT spoke.id, spoke.session_id, 0, $2, octet_length($2), repeat('a', 64), bt.id
           FROM spoke, responses.stream_block_types bt WHERE bt.code = 'text'",
    )
    .bind(turn)
    .bind(answer)
    .execute(pool)
    .await?;
    Ok(())
}

async fn left_out(fx: &Fixture, session: &str) -> anyhow::Result<i64> {
    let pool = fx.handle.pool();
    test_support::seed_session_turns(pool, session, fx.project_id, 2).await?;
    let turns: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT t.id, t.session_id, t.start_request_id
           FROM memory.operator_turns t JOIN sessions.sessions s ON s.id = t.session_id
          WHERE s.session_uuid = $1::text::uuid ORDER BY t.start_request_id DESC LIMIT 2",
    )
    .bind(session)
    .fetch_all(pool)
    .await?;
    let [(check, session_id, request), (before, ..)] = turns[..] else {
        anyhow::bail!("two turns were seeded");
    };
    sqlx::query(
        "UPDATE memory.operator_turns
            SET closed_at = now(),
                user_prompt = CASE id WHEN $1 THEN 'the check' ELSE 'Rename the button' END,
                final_assistant_text = 'Let me look.'
          WHERE id IN ($1, $2)",
    )
    .bind(check)
    .bind(before)
    .execute(pool)
    .await?;
    says(pool, check, MISSING).await?;
    says(pool, before, "Renamed.").await?;
    seed_turn_facts(&fx.handle, check, session_id, request, "pending", None).await?;
    sqlx::query("UPDATE memory.turn_facts SET finish_check = 'found' WHERE operator_turn_id = $1")
        .bind(check)
        .execute(pool)
        .await?;
    Ok(check)
}

async fn candidate(fx: &Fixture, turn: i64) -> anyhow::Result<CorrectionCandidate> {
    let mut found = fx.handle.lessons().finish_check_candidates(&[turn]).await?;
    anyhow::ensure!(found.len() == 1, "the find has no candidate");
    Ok(found.remove(0))
}

async fn save(fx: &Fixture, turn: i64) -> anyhow::Result<()> {
    let saved = SavedProposal {
        candidate: candidate(fx, turn).await?,
        proposed: ProposedLesson {
            rule: "Update the guide with the page.".to_owned(),
            kind: "correction".to_owned(),
            generalises: true,
            reason: "the guide was left out".to_owned(),
        },
        similar: serde_json::json!([]),
        model: "test-model".to_owned(),
        cost_usd: None,
        generation_id: None,
    };
    fx.handle.lessons().save_lesson_proposal(&saved).await?;
    Ok(())
}

async fn waiting(
    fx: &Fixture,
    session_id: i64,
    embedding: &[f32],
    since: DateTime<Utc>,
) -> anyhow::Result<Vec<WaitingFind>> {
    Ok(fx
        .handle
        .lessons()
        .waiting_finds_like(FindSearch {
            project_id: fx.project_id,
            session_id,
            embedding,
            embedding_model: MODEL,
            since,
            max_distance: 0.25,
        })
        .await?)
}

#[tokio::test]
async fn a_find_is_a_candidate_about_the_turn_before_the_check() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let check = left_out(&fx, OTHER_SESSION).await?;
    let lessons = fx.handle.lessons();
    assert_eq!(
        lessons.finish_check_finds(yesterday(), 10).await?,
        vec![check]
    );
    assert_eq!(
        lessons.unread_finish_check_finds(yesterday(), 10).await?,
        vec![check]
    );
    let found = candidate(&fx, check).await?;
    assert_eq!(found.source, ProposalSource::FinishCheck(check));
    assert_eq!(found.project_id, fx.project_id);
    assert_ne!(found.operator_turn_id, check);
    assert_eq!(found.user_prompt.as_deref(), Some("Rename the button"));
    assert_eq!(found.final_assistant_text.as_deref(), Some("Renamed."));
    assert_eq!(found.correcting_message.as_deref(), Some(MISSING));
    assert!(found.is_confident(1.0));

    fx.handle
        .assign_session_project(OTHER_SESSION.parse()?, "(no project)")
        .await
        .map_err(|error| anyhow::anyhow!("{error:?}"))?;
    assert!(lessons.finish_check_candidates(&[check]).await?.is_empty());
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn a_read_find_is_not_read_again() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let first = left_out(&fx, SESSION).await?;
    let second = left_out(&fx, OTHER_SESSION).await?;
    save(&fx, first).await?;
    let lessons = fx.handle.lessons();
    for (limit, unread) in [(0, vec![]), (2, vec![second])] {
        assert_eq!(
            lessons
                .unread_finish_check_finds(yesterday(), limit)
                .await?,
            unread
        );
    }
    let pending = lessons.pending_lesson_proposals(10).await?;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].candidate, candidate(&fx, first).await?);
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn reserve_find_call_stops_at_its_own_ceiling() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let lessons = fx.handle.lessons();
    assert!(lessons.reserve_lesson_proposer_call(1).await?);
    for (ceiling, reserved) in [(0, false), (2, true), (2, true), (2, false)] {
        assert_eq!(lessons.reserve_find_call(ceiling).await?, reserved);
    }
    assert!(!lessons.reserve_lesson_proposer_call(1).await?);
    assert!(lessons.reserve_lesson_proposer_call(2).await?);
    fx.db.cleanup().await?;
    Ok(())
}

async fn shows_the_text_the_proposer_read(fx: &Fixture, lesson: i64) -> anyhow::Result<()> {
    sqlx::query(
        "DELETE FROM memory.lesson_proposal_evidence
          WHERE lesson_id = $1 AND finish_check_turn_id IS NULL",
    )
    .bind(lesson)
    .execute(fx.handle.pool())
    .await?;
    let Some(shown) = fx.handle.lessons().get_lesson_candidate(lesson).await? else {
        anyhow::bail!("the lesson is not listed");
    };
    assert_eq!(shown.find_count, 1);
    assert_eq!(shown.found_missing.as_deref(), Some(MISSING));
    assert_eq!(shown.final_assistant_text.as_deref(), Some("Renamed."));
    assert_eq!(shown.correcting_message, None);
    Ok(())
}

#[tokio::test]
async fn a_waiting_find_is_found_by_its_like_and_given_to_the_lesson() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let check = left_out(&fx, OTHER_SESSION).await?;
    save(&fx, check).await?;
    let session_id = candidate(&fx, check).await?.session_id;
    let lessons = fx.handle.lessons();
    let near = unit_embedding();
    lessons.await_repeat(check, &near, MODEL).await?;
    assert!(lessons.pending_lesson_proposals(10).await?.is_empty());

    let expected = |other_session| {
        vec![WaitingFind {
            turn_id: check,
            other_session,
        }]
    };
    let since = yesterday();
    assert_eq!(
        waiting(&fx, session_id, &near, since).await?,
        expected(false)
    );
    assert_eq!(waiting(&fx, 0, &near, since).await?, expected(true));
    assert_eq!(waiting(&fx, 0, &near, Utc::now()).await?, vec![]);
    let mut far = vec![0.0; 768];
    far[1] = 1.0;
    assert_eq!(waiting(&fx, 0, &far, since).await?, vec![]);

    let lesson = create_test_lesson(&fx, "Update the guide with the page.").await?;
    assert_eq!(lessons.give_finds_to_lesson(lesson, &[check]).await?, 1);
    assert_eq!(lessons.give_finds_to_lesson(lesson, &[check]).await?, 0);
    assert_eq!(waiting(&fx, 0, &near, since).await?, vec![]);
    assert_eq!(lessons.count_promotion_evidence(lesson).await?, 2);
    shows_the_text_the_proposer_read(&fx, lesson).await?;
    fx.db.cleanup().await?;
    Ok(())
}
