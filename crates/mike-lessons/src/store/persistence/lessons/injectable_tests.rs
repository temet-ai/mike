use std::collections::BTreeMap;

use uuid::Uuid;

use crate::store::persistence::lessons::situation_test_fixture::SituationFixture;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::test_support::{seed_project, seed_session_turns};

const SOURCE: &str = "worked_example";

async fn found(f: &SituationFixture, ids: &[i64]) -> anyhow::Result<BTreeMap<i64, bool>> {
    Ok(f.handle
        .lessons()
        .list_project_injectable_lessons()
        .await?
        .into_iter()
        .filter(|row| ids.contains(&row.id))
        .map(|row| (row.id, row.only_for_prompts))
        .collect())
}

#[tokio::test]
async fn situation_opening_of_a_reviews_text_is_marked_and_a_shape_pass_text_is_not()
-> anyhow::Result<()> {
    let f = SituationFixture::shared().await?;
    let long = f.lesson("Tag the build, and check it").await?;
    let shaped = f.rewritten(long, "Tag the build", "shape_pass").await?;
    let old = f.lesson("Check the packaged binary").await?;
    let new = f
        .rewritten(
            old,
            "On a release build, check the packaged binary",
            "project_review",
        )
        .await?;
    let disputed = f.lesson("Rebuild the index by hand").await?;
    f.taken_out_of_rules_file(disputed).await?;
    let ids = [long, shaped, old, new, disputed];
    let expected = BTreeMap::from([(shaped, false), (new, true), (disputed, true)]);
    assert_eq!(found(&f, &ids).await?, expected);
    Ok(())
}

async fn marked(f: &SituationFixture, topic: &str, source: &str) -> anyhow::Result<i64> {
    let id = f
        .lesson(
            "Previously, when a socket path is too long, shorten the test folder. \
             Verified by a passing suite. Limits: one platform.",
        )
        .await?;
    sqlx::query(
        "UPDATE memory.lessons SET topic = $2 || $1::text, source_id = s.id
           FROM memory.lesson_sources s WHERE s.code = $3 AND memory.lessons.id = $1",
    )
    .bind(id)
    .bind(topic)
    .bind(source)
    .execute(f.handle.pool())
    .await?;
    f.taken_out_of_rules_file(id).await?;
    Ok(id)
}

async fn proved(
    f: &SituationFixture,
    lesson: i64,
    (project, independent): (i64, bool),
) -> anyhow::Result<()> {
    let (pool, session) = (f.handle.pool(), Uuid::new_v4());
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now())",
    )
    .bind(session)
    .bind(project)
    .execute(pool)
    .await?;
    seed_session_turns(pool, &session.to_string(), project, 1).await?;
    sqlx::query(
        "WITH proof AS (
             INSERT INTO memory.lesson_proposal_evidence
                    (lesson_id, operator_turn_id, model, worked_turn_id, worked_kind,
                     worked_request_ids, worked_independent)
             SELECT $1, t.id, 'test', t.id, 'recovery', ARRAY[t.start_request_id], $3
               FROM memory.operator_turns t
               JOIN sessions.sessions s ON s.id = t.session_id
              WHERE s.session_uuid = $2
             RETURNING worked_turn_id)
         UPDATE memory.lessons SET source_turn_id = proof.worked_turn_id FROM proof
          WHERE id = $1 AND source_turn_id IS NULL",
    )
    .bind(lesson)
    .bind(session)
    .bind(independent)
    .execute(pool)
    .await?;
    Ok(())
}

async fn contradicts(f: &SituationFixture, from: i64, to: i64) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.lesson_relations
                (from_lesson_id, to_lesson_id, kind_id, method_id, status_id, detector_version)
         SELECT $1, $2, k.id, m.id, s.id, 'test'
           FROM memory.lesson_relation_kinds k, memory.lesson_relation_methods m,
                memory.lesson_relation_statuses s
          WHERE k.code = 'contradicts' AND m.code = 'write_time' AND s.code = 'proposed'",
    )
    .bind(from)
    .bind(to)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn injectable_worked_example_needs_two_independent_sessions_of_its_project()
-> anyhow::Result<()> {
    let f = SituationFixture::shared().await?;
    let elsewhere = seed_project(f.handle.pool(), &format!("/other/{}", Uuid::new_v4())).await?;
    let (here, away) = ((f.project, true), (elsewhere, true));
    let twice = marked(&f, "technique:socket-", SOURCE).await?;
    let once = marked(&f, "technique:socket-", SOURCE).await?;
    let copied = marked(&f, "technique:socket-", SOURCE).await?;
    let abroad = marked(&f, "technique:socket-", SOURCE).await?;
    proved(&f, once, here).await?;
    for (lesson, second) in [(twice, here), (copied, (f.project, false)), (abroad, away)] {
        proved(&f, lesson, here).await?;
        proved(&f, lesson, second).await?;
    }
    let ids = [twice, once, copied, abroad];
    assert_eq!(found(&f, &ids).await?, BTreeMap::from([(twice, true)]));
    sqlx::query(
        "UPDATE memory.operator_turns SET reaction = 'corrected'
          WHERE id = (SELECT max(worked_turn_id) FROM memory.lesson_proposal_evidence
                       WHERE lesson_id = $1)",
    )
    .bind(twice)
    .execute(f.handle.pool())
    .await?;
    assert!(found(&f, &ids).await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn injectable_worked_example_with_one_mark_or_a_dispute_is_left_out() -> anyhow::Result<()> {
    let f = SituationFixture::shared().await?;
    let here = (f.project, true);
    let no_topic = marked(&f, "sockets-", SOURCE).await?;
    let bad_topic = marked(&f, "technique:Socket Path-", SOURCE).await?;
    let no_source = marked(&f, "technique:socket-", "operator").await?;
    let disputed = marked(&f, "technique:socket-", SOURCE).await?;
    let rule = f.lesson("Keep the test folder where it is").await?;
    contradicts(&f, disputed, rule).await?;
    for lesson in [no_topic, bad_topic, no_source, disputed] {
        proved(&f, lesson, here).await?;
        proved(&f, lesson, here).await?;
    }
    let ids = [no_topic, bad_topic, no_source, disputed, rule];
    assert_eq!(found(&f, &ids).await?, BTreeMap::from([(rule, false)]));
    Ok(())
}
