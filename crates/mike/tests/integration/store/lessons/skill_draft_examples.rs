use mike::store::persistence::lessons::skill_drafts::{DraftTarget, WORKED_EXAMPLE_KIND};
use mike::store::persistence::lessons_repo::LessonsPersist as _;
use mike::store::persistence::test_support;
use serde_json::json;
use uuid::Uuid;

use super::skill_drafts::{Fixture, draft, fixture};
use crate::store::support::vector_to_text_literal;

const TOPIC: &str = "storage-changes";
const OTHER_TOPIC: &str = "release-notes";
const OTHER_AXIS: usize = 10;
const FAR_AXIS: usize = 20;

struct Row<'a> {
    project_id: i64,
    topic: &'a str,
    text: &'a str,
    source: &'a str,
    source_turn_id: Option<i64>,
    placement: &'a str,
    at: &'a [(usize, f32)],
}

async fn insert(fx: &Fixture, row: Row<'_>) -> anyhow::Result<i64> {
    let mut vector = vec![0.0_f32; 768];
    for (axis, value) in row.at {
        vector[*axis] = *value;
    }
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.lessons
            (project_id, kind_id, topic, text, stage_id, source_id, placement_id, placed_at,
             audience, embedding, embedding_model, embedded_at, source_turn_id)
         SELECT $1, k.id, $2, $3, st.id, src.id, p.id, now(),
                'any', $6::vector, 'bge-small-en-v1.5', now(), $7
           FROM memory.lesson_kinds k, memory.lesson_stages st, memory.lesson_sources src,
                memory.lesson_placements p
          WHERE k.code = 'convention' AND st.code = 'daily' AND src.code = $4 AND p.code = $5
         RETURNING id",
    )
    .bind(row.project_id)
    .bind(row.topic)
    .bind(row.text)
    .bind(row.source)
    .bind(row.placement)
    .bind(vector_to_text_literal(&vector))
    .bind(row.source_turn_id)
    .fetch_one(fx.handle.pool())
    .await?)
}

async fn rule(fx: &Fixture, topic: &str, at: &[(usize, f32)]) -> anyhow::Result<i64> {
    let row = Row {
        project_id: fx.project_id,
        topic,
        text: "Check the applied version before changing it.",
        source: "judge",
        source_turn_id: None,
        placement: "skill",
        at,
    };
    insert(fx, row).await
}

async fn proving_turns(fx: &Fixture) -> anyhow::Result<Vec<i64>> {
    let sessions = [Uuid::new_v4().to_string(), Uuid::new_v4().to_string()];
    let pool = fx.handle.pool();
    test_support::seed_two_sessions(pool, &sessions[0], &sessions[1], fx.project_id).await?;
    for session in &sessions {
        test_support::seed_session_turns(pool, session, fx.project_id, 1).await?;
    }
    Ok(
        sqlx::query_scalar(
            "SELECT id FROM memory.operator_turns WHERE project_id = $1 ORDER BY id",
        )
        .bind(fx.project_id)
        .fetch_all(pool)
        .await?,
    )
}

async fn proved(fx: &Fixture, example: i64, turns: &[i64]) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.lesson_proposal_evidence
            (lesson_id, operator_turn_id, model, worked_turn_id, worked_kind, worked_request_ids,
             worked_independent)
         SELECT $1, t.id, 'test-model', t.id, 'example-' || $1::text, ARRAY[t.start_request_id], true
           FROM memory.operator_turns t
          WHERE t.id = ANY($2)",
    )
    .bind(example)
    .bind(turns)
    .execute(fx.handle.pool())
    .await?;
    Ok(())
}

async fn example(
    fx: &Fixture,
    slug: &str,
    at: &[(usize, f32)],
    turns: &[i64],
) -> anyhow::Result<i64> {
    let topic = format!("technique:{slug}");
    let text = format!(
        "Previously, when a {slug} change stalled, reading the lock holder first found the cause. \
         Verified by the change finishing. Limits: one writer at a time."
    );
    let row = Row {
        project_id: fx.project_id,
        topic: &topic,
        text: &text,
        source: "worked_example",
        source_turn_id: turns.first().copied(),
        placement: "memory",
        at,
    };
    let id = insert(fx, row).await?;
    proved(fx, id, turns).await?;
    Ok(id)
}

async fn next_topic(fx: &Fixture) -> anyhow::Result<Option<DraftTarget>> {
    Ok(fx.handle.lessons().next_skill_draft_target().await?)
}

async fn target(fx: &Fixture) -> anyhow::Result<DraftTarget> {
    next_topic(fx)
        .await?
        .ok_or_else(|| anyhow::anyhow!("a topic with two lessons must be a target"))
}

async fn drafted_from(fx: &Fixture, target: &DraftTarget) -> anyhow::Result<Vec<i64>> {
    let lessons = fx.handle.lessons().skill_draft_lessons(target).await?;
    Ok(lessons.into_iter().map(|lesson| lesson.id).collect())
}

async fn write_draft(fx: &Fixture, target: &DraftTarget, ids: &[i64]) -> anyhow::Result<()> {
    fx.handle
        .lessons()
        .insert_skill_draft(draft(target, ids, &json!([])))
        .await?;
    Ok(())
}

#[tokio::test]
async fn examples_join_the_draft_of_their_nearest_topic_but_never_open_one() -> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let turns = proving_turns(&fx).await?;
    let near = example(&fx, "near", &[(0, 1.0), (1, 0.4)], &turns).await?;
    let nearest = example(&fx, "nearest", &[(0, 1.0), (1, 0.1)], &turns).await?;
    let elsewhere = example(&fx, "elsewhere", &[(OTHER_AXIS, 1.0)], &turns).await?;
    example(&fx, "far", &[(FAR_AXIS, 1.0)], &turns).await?;
    sqlx::query(
        "UPDATE memory.lessons
            SET topic = 'technique:shared-slug',
                placement_id = (SELECT id FROM memory.lesson_placements WHERE code = 'skill')
          WHERE id = ANY($1)",
    )
    .bind(vec![near, nearest])
    .execute(fx.handle.pool())
    .await?;

    let first = rule(&fx, TOPIC, &[(0, 1.0)]).await?;
    assert!(
        next_topic(&fx).await?.is_none(),
        "two examples, or one lesson with examples, are not enough for a draft"
    );
    let second = rule(&fx, TOPIC, &[(0, 1.0), (2, 0.1)]).await?;
    let storage = target(&fx).await?;
    assert_eq!(
        (storage.topic.as_str(), storage.lesson_watermark),
        (TOPIC, second)
    );

    let mut lessons = fx.handle.lessons().skill_draft_lessons(&storage).await?;
    let ids: Vec<i64> = lessons.iter().map(|lesson| lesson.id).collect();
    assert_eq!(ids, vec![first, second, nearest, near]);
    let kinds: Vec<&str> = lessons.iter().map(|lesson| lesson.kind.as_str()).collect();
    assert_eq!(
        kinds,
        vec![
            "convention",
            "convention",
            WORKED_EXAMPLE_KIND,
            WORKED_EXAMPLE_KIND
        ]
    );
    let reviewed = fx.handle.lessons().skill_draft_lessons_by_id(&ids).await?;
    lessons.sort_by_key(|lesson| lesson.id);
    assert_eq!(reviewed, lessons, "the reviewer reads what the author read");
    write_draft(&fx, &storage, &ids).await?;

    let notes = [
        rule(&fx, OTHER_TOPIC, &[(OTHER_AXIS, 1.0)]).await?,
        rule(&fx, OTHER_TOPIC, &[(OTHER_AXIS, 1.0), (1, 0.1)]).await?,
    ];
    let release = target(&fx).await?;
    let ids = drafted_from(&fx, &release).await?;
    assert_eq!(ids, vec![notes[0], notes[1], elsewhere]);
    write_draft(&fx, &release, &ids).await?;

    let third = example(&fx, "third", &[(0, 1.0), (1, 0.5)], &turns).await?;
    example(&fx, "fourth", &[(0, 1.0), (1, 0.6)], &turns).await?;
    assert!(
        next_topic(&fx).await?.is_none(),
        "an example alone does not reopen a drafted topic"
    );
    let added = rule(&fx, TOPIC, &[(0, 1.0)]).await?;
    let reopened = target(&fx).await?;
    assert_eq!(
        drafted_from(&fx, &reopened).await?,
        vec![first, second, added, nearest, near, third],
        "the three nearest examples are taken"
    );
    fx.finish().await
}

const UNFIT: [(&str, &str); 12] = [
    (
        "raw",
        "UPDATE memory.lessons
                SET stage_id = (SELECT id FROM memory.lesson_stages WHERE code = 'raw')
              WHERE id = $1",
    ),
    (
        "expired",
        "UPDATE memory.lessons SET expires_at = now() - interval '1 day' WHERE id = $1",
    ),
    (
        "for-the-operator",
        "UPDATE memory.lessons SET audience = 'operator' WHERE id = $1",
    ),
    (
        "for-a-stage-role",
        "UPDATE memory.lessons SET audience = 'stage_role', audience_role = 'reviewer'
              WHERE id = $1",
    ),
    (
        "for-one-agent",
        "UPDATE memory.lessons SET agent_id = (SELECT max(id) FROM agents.agents) WHERE id = $1",
    ),
    (
        "for-one-machine",
        "UPDATE memory.lessons
                SET machine_uuid = (SELECT machine_uuid FROM projects.machines LIMIT 1)
              WHERE id = $1",
    ),
    (
        "not-from-work",
        "UPDATE memory.lessons
                SET source_id = (SELECT id FROM memory.lesson_sources WHERE code = 'judge')
              WHERE id = $1",
    ),
    (
        "other-vectors",
        "UPDATE memory.lessons SET embedding_model = 'another-model' WHERE id = $1",
    ),
    (
        "one-session",
        "DELETE FROM memory.lesson_proposal_evidence
              WHERE lesson_id = $1
                AND operator_turn_id = (SELECT max(id) FROM memory.operator_turns)",
    ),
    (
        "dependent",
        "UPDATE memory.lesson_proposal_evidence SET worked_independent = false
              WHERE lesson_id = $1
                AND operator_turn_id = (SELECT max(id) FROM memory.operator_turns)",
    ),
    (
        "contradicting",
        "INSERT INTO memory.lesson_relations
                (from_lesson_id, to_lesson_id, kind_id, method_id, status_id, detector_version)
             SELECT $1, (SELECT min(id) FROM memory.lessons), k.id, m.id, s.id, 'test'
               FROM memory.lesson_relation_kinds k, memory.lesson_relation_methods m,
                    memory.lesson_relation_statuses s
              WHERE k.code = 'contradicts' AND m.code = 'write_time' AND s.code = 'proposed'",
    ),
    (
        "superseded",
        "INSERT INTO memory.lesson_relations
                (from_lesson_id, to_lesson_id, kind_id, method_id, status_id, detector_version)
             SELECT (SELECT min(id) FROM memory.lessons), $1, k.id, m.id, s.id, 'test'
               FROM memory.lesson_relation_kinds k, memory.lesson_relation_methods m,
                    memory.lesson_relation_statuses s
              WHERE k.code = 'supersedes' AND m.code = 'write_time' AND s.code = 'confirmed'",
    ),
];

#[tokio::test]
async fn an_unproved_disputed_or_narrower_example_stays_out_of_a_draft() -> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let pool = fx.handle.pool();
    let turns = proving_turns(&fx).await?;
    let first = rule(&fx, TOPIC, &[(0, 1.0)]).await?;
    let second = rule(&fx, TOPIC, &[(0, 1.0)]).await?;
    sqlx::query("INSERT INTO agents.agents (name) VALUES ('storage-developer')")
        .execute(pool)
        .await?;
    for (slug, change) in UNFIT {
        let id = example(&fx, slug, &[(0, 1.0)], &turns).await?;
        let changed = sqlx::query(change).bind(id).execute(pool).await?;
        assert_eq!(changed.rows_affected(), 1, "{slug}");
    }
    let elsewhere = test_support::seed_project(pool, "/tmp/skill-draft-examples-other").await?;
    let foreign = example(&fx, "of-another-project", &[(0, 1.0)], &turns).await?;
    sqlx::query("UPDATE memory.lessons SET project_id = $2 WHERE id = $1")
        .bind(foreign)
        .bind(elsewhere)
        .execute(pool)
        .await?;
    let fit = example(&fx, "fit", &[(0, 1.0), (1, 0.4)], &turns).await?;

    let storage = target(&fx).await?;
    assert_eq!(
        drafted_from(&fx, &storage).await?,
        vec![first, second, fit],
        "only the example that is proved, undisputed and project-wide is taken"
    );
    fx.finish().await
}
