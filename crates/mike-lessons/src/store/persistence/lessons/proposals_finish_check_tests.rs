use chrono::{DateTime, Duration, Utc};

use super::{
    Fixture, OTHER_SESSION, SESSION, create_test_lesson, fixture, no_evidence, seed_turn_facts,
    test_support, unit_embedding,
};
use crate::lesson_proposer::finish_checks::reach::Reach;
use crate::lesson_proposer::prompt::ProposedLesson;
use crate::store::persistence::lessons::proposals::finish_checks::{FindSearch, FromFinds};
use crate::store::persistence::lessons::proposals::queue::SavedProposal;
use crate::store::persistence::lessons::proposals::{
    CorrectionCandidate, EvidenceWrite, NewCandidateLesson, ProposalSource,
};
use crate::store::persistence::lessons_repo::LessonsPersist as _;

const MISSING: &str = "One thing was missing: the guide still names the old button.";
const MODEL: &str = "test-embedder";
const ELSEWHERE: &str = "/projects/somewhere-else";
const NO_PROJECT: &str = "(no project)";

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
    test_support::seed_final_answers(pool, &[turn]).await
}

pub(super) async fn left_out(fx: &Fixture, session: &str) -> anyhow::Result<i64> {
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

async fn move_session(fx: &Fixture, session: &str, project: &str) -> anyhow::Result<()> {
    fx.handle
        .assign_session_project(session.parse()?, project)
        .await
        .map_err(|error| anyhow::anyhow!("{error:?}"))?;
    Ok(())
}

fn at_distance(distance: f32) -> Vec<f32> {
    let cosine = 1.0 - distance;
    let mut vector = vec![0.0; 768];
    vector[0] = cosine;
    vector[1] = cosine.mul_add(-cosine, 1.0).sqrt();
    vector
}

fn search(project_id: i64, session_id: i64, embedding: &[f32]) -> FindSearch<'_> {
    FindSearch {
        project_id,
        session_id,
        embedding,
        embedding_model: MODEL,
        since: yesterday(),
    }
}

async fn waiting_near(fx: &Fixture, of: FindSearch<'_>) -> anyhow::Result<Vec<(i64, i64)>> {
    let near = fx.handle.lessons().waiting_finds_near(of).await?;
    Ok(near.iter().map(|f| (f.find_id, f.project_id)).collect())
}

async fn lessons_near(fx: &Fixture, project_id: i64) -> anyhow::Result<Vec<(i64, bool, bool)>> {
    let away = at_distance(0.55);
    let near = fx
        .handle
        .lessons()
        .lessons_near_find(search(project_id, 0, &away))
        .await?;
    Ok(near
        .iter()
        .map(|l| (l.lesson_id, l.shared, l.by_mike))
        .collect())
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

#[tokio::test]
async fn a_find_of_a_session_without_a_project_is_read_and_settled() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let check = left_out(&fx, OTHER_SESSION).await?;
    move_session(&fx, OTHER_SESSION, NO_PROJECT).await?;
    let lessons = fx.handle.lessons();
    assert_eq!(
        lessons.unread_finish_check_finds(yesterday(), 10).await?,
        vec![check]
    );
    let found = candidate(&fx, check).await?;
    assert_eq!(found.project_id, fx.handle.sentinel_project_id().await?);
    save(&fx, check).await?;
    assert_eq!(lessons.pending_lesson_proposals(10).await?.len(), 1);

    let similar = serde_json::json!([]);
    let without_a_rule = EvidenceWrite {
        source: found.source,
        ..no_evidence(fx.verdict_id, found.operator_turn_id, &similar)
    };
    assert!(lessons.record_evidence(without_a_rule).await?.is_some());
    assert!(lessons.pending_lesson_proposals(10).await?.is_empty());
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn waiting_finds_near_is_other_sessions_of_any_project_within_the_distance()
-> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let check = left_out(&fx, OTHER_SESSION).await?;
    save(&fx, check).await?;
    test_support::seed_project(fx.handle.pool(), ELSEWHERE).await?;
    move_session(&fx, OTHER_SESSION, ELSEWHERE).await?;
    let found = candidate(&fx, check).await?;
    assert_ne!(found.project_id, fx.project_id);
    let lessons = fx.handle.lessons();
    let of = |embedding| search(fx.project_id, 0, embedding);
    let away = at_distance(0.55);
    assert_eq!(waiting_near(&fx, of(&away)).await?, vec![]);
    lessons
        .await_repeat(check, &unit_embedding(), MODEL)
        .await?;
    assert!(lessons.pending_lesson_proposals(10).await?.is_empty());

    assert_eq!(
        waiting_near(&fx, of(&away)).await?,
        vec![(check, found.project_id)]
    );
    let too_far = at_distance(0.65);
    assert_eq!(waiting_near(&fx, of(&too_far)).await?, vec![]);
    let same_session = search(fx.project_id, found.session_id, &away);
    assert_eq!(waiting_near(&fx, same_session).await?, vec![]);
    let after_the_find: DateTime<Utc> = sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(fx.handle.pool())
        .await?;
    let too_late = FindSearch {
        since: after_the_find,
        ..of(&away)
    };
    assert_eq!(waiting_near(&fx, too_late).await?, vec![]);
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn lessons_near_find_leaves_out_another_projects_lesson_mike_did_not_write()
-> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let lesson = create_test_lesson(&fx, "Write a new thing into its list.").await?;
    let elsewhere = fx.handle.sentinel_project_id().await?;
    let pool = fx.handle.pool();
    for project in [fx.project_id, elsewhere] {
        assert_eq!(
            lessons_near(&fx, project).await?,
            vec![(lesson, false, true)]
        );
    }
    sqlx::query(
        "UPDATE memory.lessons SET source_id = s.id
           FROM memory.lesson_sources s WHERE s.code <> 'judge' AND lessons.id = $1",
    )
    .bind(lesson)
    .execute(pool)
    .await?;
    assert_eq!(
        lessons_near(&fx, fx.project_id).await?,
        vec![(lesson, false, false)]
    );
    assert_eq!(lessons_near(&fx, elsewhere).await?, vec![]);
    sqlx::query("UPDATE memory.lessons SET topic = 'shared:lists' WHERE id = $1")
        .bind(lesson)
        .execute(pool)
        .await?;
    assert_eq!(
        lessons_near(&fx, elsewhere).await?,
        vec![(lesson, true, false)]
    );
    sqlx::query(
        "UPDATE memory.lessons
            SET archived_at = now(), stage_id = 4,
                archived_reason_id = (SELECT min(id) FROM memory.lesson_archived_reasons)
          WHERE id = $1",
    )
    .bind(lesson)
    .execute(pool)
    .await?;
    assert_eq!(lessons_near(&fx, fx.project_id).await?, vec![]);
    fx.db.cleanup().await?;
    Ok(())
}

async fn topic(fx: &Fixture, lesson: i64) -> anyhow::Result<Option<String>> {
    Ok(
        sqlx::query_scalar("SELECT topic FROM memory.lessons WHERE id = $1")
            .bind(lesson)
            .fetch_one(fx.handle.pool())
            .await?,
    )
}

#[tokio::test]
async fn back_lesson_with_finds_gives_them_and_shares_it_under_its_own_topic() -> anyhow::Result<()>
{
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let first = left_out(&fx, OTHER_SESSION).await?;
    let second = left_out(&fx, SESSION).await?;
    save(&fx, first).await?;
    let lessons = fx.handle.lessons();
    lessons
        .await_repeat(first, &unit_embedding(), MODEL)
        .await?;
    let lesson = create_test_lesson(&fx, "Update the guide with the page.").await?;
    let similar = serde_json::json!([]);
    let backs = |turn: i64, operator_turn_id| EvidenceWrite {
        source: ProposalSource::FinishCheck(turn),
        lesson_id: Some(lesson),
        ..no_evidence(fx.verdict_id, operator_turn_id, &similar)
    };
    let before = candidate(&fx, second).await?.operator_turn_id;
    lessons
        .back_lesson_with_finds(backs(second, before), &[first], false)
        .await?;
    assert_eq!(topic(&fx, lesson).await?, None);
    assert_eq!(lessons.count_promotion_evidence(lesson).await?, 3);
    let away = at_distance(0.1);
    let of = search(fx.project_id, 0, &away);
    assert_eq!(waiting_near(&fx, of).await?, vec![]);

    for (before_it, expected) in [
        (None, "shared:before-stopping"),
        (Some("guides"), "shared:guides"),
        (Some("shared:docs"), "shared:docs"),
    ] {
        sqlx::query("UPDATE memory.lessons SET topic = $2 WHERE id = $1")
            .bind(lesson)
            .bind(before_it)
            .execute(fx.handle.pool())
            .await?;
        let next = left_out(&fx, SESSION).await?;
        lessons
            .back_lesson_with_finds(backs(next, before), &[], true)
            .await?;
        assert_eq!(topic(&fx, lesson).await?.as_deref(), Some(expected));
    }
    let nothing_to_back = EvidenceWrite {
        lesson_id: None,
        ..backs(second, before)
    };
    assert!(
        lessons
            .back_lesson_with_finds(nothing_to_back, &[], true)
            .await
            .is_err()
    );
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn a_lesson_from_finds_of_two_projects_is_shared_and_shows_what_was_read()
-> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let check = left_out(&fx, OTHER_SESSION).await?;
    save(&fx, check).await?;
    move_session(&fx, OTHER_SESSION, NO_PROJECT).await?;
    let found = candidate(&fx, check).await?;
    let embedding = unit_embedding();
    let similar = serde_json::json!([]);
    let lesson = fx
        .handle
        .lessons()
        .create_candidate_lesson(
            NewCandidateLesson {
                kind: "correction",
                text: "Update the guide with the page.",
                source_turn_id: found.operator_turn_id,
                session_db_id: found.session_id,
                request_id: None,
                embedding: &embedding,
                embedding_model: MODEL,
                shape: None,
                relations: &[],
                placement: None,
                from_finds: Some(FromFinds {
                    reach: Reach {
                        project_id: fx.project_id,
                        shared: true,
                    },
                    others: &[],
                }),
            },
            EvidenceWrite {
                source: found.source,
                ..no_evidence(fx.verdict_id, found.operator_turn_id, &similar)
            },
        )
        .await?;
    let Some(lesson) = lesson else {
        anyhow::bail!("a find without a project made no lesson");
    };
    assert_eq!(
        topic(&fx, lesson).await?.as_deref(),
        Some("shared:before-stopping")
    );
    let Some(shown) = fx.handle.lessons().get_lesson_candidate(lesson).await? else {
        anyhow::bail!("the lesson is not listed");
    };
    assert_eq!(shown.project_id, Some(fx.project_id));
    assert_eq!(shown.find_count, 1);
    assert_eq!(shown.found_missing.as_deref(), Some(MISSING));
    assert_eq!(shown.final_assistant_text.as_deref(), Some("Renamed."));
    assert_eq!(shown.correcting_message, None);
    fx.db.cleanup().await?;
    Ok(())
}
