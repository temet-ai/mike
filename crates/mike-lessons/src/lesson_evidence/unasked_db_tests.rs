use super::*;
use crate::lesson_evidence::reviews;
use crate::store::persistence::test_support::{TestDb, seed_captured_request, seed_project};

const EDITED: &str = "WITH used AS (
        INSERT INTO tools.uses (wire_tool_use_id, request_id, ord, tool_name, input, session_id,
                                file_path, operation, created_at)
        SELECT 'toolu_' || gen_random_uuid(), r.id, $2, 'Edit',
               jsonb_build_object('file_path', $3::text, 'old_string', $4::text, 'new_string', $5::text),
               r.session_id, $3, 'write', now() - make_interval(mins => 60 - $2)
          FROM requests.requests r WHERE r.id = $1
        RETURNING id, request_id, session_id)
    INSERT INTO tools.results (request_id, tool_use_id, ord, is_error, content, content_sha256,
                               content_bytes, session_id)
    SELECT request_id, id, $2, false, '\"ok\"', 'sha', 4, session_id FROM used";
const CHECKPOINT: &str = "WITH thread AS (
        INSERT INTO work.threads (project_id, slug, title, status)
        VALUES ($1, 'export', 'export', 'active') RETURNING id)
    INSERT INTO work.thread_log (thread_id, ord, session_uuid, summary, kind)
    SELECT id, 1, $2, 'The export was cut over on 2026-12-23 and checked.', 'checkpoint' FROM thread";
const LESSONS: &str = "INSERT INTO memory.lessons
        (project_id, session_id, kind_id, text, stage_id, source_id, topic, created_at)
 SELECT $1, $2, k.id, t.text, 2, s.id, t.topic, now() - t.age
   FROM (VALUES (1, 'Tag the image before the push.', 'build-tags', interval '3 hours'),
                (2, 'Sweep the build folder at night.', 'build-sweep', interval '2 hours'))
        AS t(n, text, topic, age)
   JOIN memory.lesson_sources s ON s.code = 'harvester'
   JOIN memory.lesson_kinds k ON k.code = 'convention'
  ORDER BY t.n RETURNING id";
const REPLACED: &str = "WITH related AS (
        INSERT INTO memory.lesson_relations
               (from_lesson_id, to_lesson_id, kind_id, method_id, status_id, detector_version)
        SELECT $1, $2, k.id, m.id, s.id, 'test'
          FROM memory.lesson_relation_kinds k, memory.lesson_relation_methods m,
               memory.lesson_relation_statuses s
         WHERE k.code = 'supersedes' AND m.code = 'declared' AND s.code = 'confirmed')
    UPDATE memory.lessons l
       SET stage_id = 4, archived_at = now(), archived_reason_id = r.id
      FROM memory.lesson_archived_reasons r
     WHERE l.id = $2 AND r.code = 'superseded'";
const TAUGHT: &str = "SELECT axis || ' ' || target || ' by ' || source
   FROM decisions.learning_evidence
  WHERE session_id = $1 AND role = 'fit' AND NOT whole_point
  ORDER BY 1";
const WRITTEN: &str = "SELECT count(*) FROM decisions.learning_examples WHERE session_id = $1";
const RULE: &str = "- Main sessions stay at xhigh effort by default (Dawid, 2026-12-23).";

#[tokio::test]
async fn what_authors_file_is_learned_once_corrected_when_it_moves_and_withdrawn_when_it_goes()
-> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let db = server.acquire().await?;
    let persist = db.persist().await?;
    let pool = persist.pool();
    let path = format!("/filed/{}", uuid::Uuid::new_v4());
    let project = seed_project(pool, &path).await?;
    let session_uuid = uuid::Uuid::new_v4();
    let request =
        seed_captured_request(pool, &session_uuid.to_string(), project, "primary", b"{}").await?;
    let session: i64 = sqlx::query_scalar("SELECT session_id FROM requests.requests WHERE id = $1")
        .bind(request)
        .fetch_one(pool)
        .await?;
    let edited = async |ord: i32, file: &str, before: &str, after: &str| -> anyhow::Result<()> {
        sqlx::query(EDITED)
            .bind(request)
            .bind(ord)
            .bind(format!("{path}/{file}"))
            .bind(before)
            .bind(after)
            .execute(pool)
            .await?;
        Ok(())
    };
    let since = Utc::now() - chrono::Duration::days(1);
    let taught = async || -> anyhow::Result<Vec<String>> {
        sync(&persist, since).await?;
        let taught = sqlx::query_scalar(TAUGHT).bind(session);
        Ok(taught.fetch_all(pool).await?)
    };
    let written = async || -> anyhow::Result<i64> {
        let written = sqlx::query_scalar(WRITTEN).bind(session);
        Ok(written.fetch_one(pool).await?)
    };

    edited(1, ".claude/rules/effort.md", "", RULE).await?;
    sqlx::query(CHECKPOINT)
        .bind(project)
        .bind(session_uuid)
        .execute(pool)
        .await?;
    let lessons: Vec<i64> = sqlx::query_scalar(LESSONS)
        .bind(project)
        .bind(session)
        .fetch_all(pool)
        .await?;
    for (lesson, topic) in lessons.iter().zip(["build-tags", "build-sweep"]) {
        reviews::authored(&persist, *lesson, Some(topic), None).await;
    }
    let in_a_rule = [
        "candidate_* false by filed_apart",
        "home rule by filed_as_guidance",
        "lesson_* false by logged_as_progress",
        "lesson_* true by filed_as_guidance",
        "persona false by filed_as_guidance",
    ];
    assert_eq!(taught().await?, in_a_rule);
    let rows = written().await?;
    assert_eq!(taught().await?, in_a_rule);
    assert_eq!(written().await?, rows, "reading it again writes nothing");

    edited(2, ".claude/rules/effort.md", RULE, "").await?;
    edited(3, ".claude/skills/routing/SKILL.md", "", RULE).await?;
    sqlx::query(REPLACED)
        .bind(lessons[1])
        .bind(lessons[0])
        .execute(pool)
        .await?;
    let moved = [
        "candidate_* true by topic_taken_over",
        "home skill by filed_as_guidance",
        "lesson_* false by logged_as_progress",
        "lesson_* true by filed_as_guidance",
        "persona false by filed_as_guidance",
    ];
    assert_eq!(taught().await?, moved);

    edited(4, ".claude/skills/routing/SKILL.md", RULE, "").await?;
    assert_eq!(taught().await?, [moved[0], moved[2]]);
    db.cleanup().await
}
