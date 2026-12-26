use super::world::World;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::test_support::seed_session_turns;

const MIN_JUDGED: i64 = 10;
const FLOOR: f64 = 0.15;

async fn retired(w: &World) -> anyhow::Result<Vec<(i64, String)>> {
    let mut conn = w.persist.pool().acquire().await?;
    w.persist
        .lessons()
        .retire_lessons_by_outcome(&mut conn, MIN_JUDGED, FLOOR)
        .await?;
    Ok(sqlx::query_as(
        "SELECT id, retired_reason FROM memory.lessons WHERE retired_at IS NOT NULL ORDER BY id",
    )
    .fetch_all(&mut *conn)
    .await?)
}

async fn rewritten_from(w: &World, new: i64, old: i64) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.lesson_relations
             (from_lesson_id, to_lesson_id, kind_id, method_id, status_id, detector_version,
              decided_at, decided_by)
         SELECT $1, $2, k.id, m.id, s.id, 'test', now(), 'shape_pass'
           FROM memory.lesson_relation_kinds k, memory.lesson_relation_methods m,
                memory.lesson_relation_statuses s
          WHERE k.code = 'supersedes' AND m.code = 'rewritten' AND s.code = 'confirmed'",
    )
    .bind(new)
    .bind(old)
    .execute(w.persist.pool())
    .await?;
    Ok(())
}

async fn typed_by_the_operator(w: &World, project: i64, lesson: i64) -> anyhow::Result<()> {
    let session = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now())",
    )
    .bind(session)
    .bind(project)
    .execute(w.persist.pool())
    .await?;
    seed_session_turns(w.persist.pool(), &session.to_string(), project, 1).await?;
    sqlx::query(
        "WITH turn AS (
             UPDATE memory.operator_turns t SET user_prompt = 'Note this. ' || upper(l.text)
               FROM memory.lessons l, sessions.sessions s
              WHERE l.id = $1 AND s.session_uuid = $2 AND t.session_id = s.id
             RETURNING t.id
         )
         UPDATE memory.lessons SET source_turn_id = (SELECT id FROM turn) WHERE id = $1",
    )
    .bind(lesson)
    .bind(session)
    .execute(w.persist.pool())
    .await?;
    Ok(())
}

async fn saved_by_nobody_known(w: &World, lesson: i64) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE memory.lessons
            SET source_id = (SELECT id FROM memory.lesson_sources WHERE code = 'operator')
          WHERE id = $1",
    )
    .bind(lesson)
    .execute(w.persist.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn advice_that_was_corrected_is_retired_only_when_receipts_say_so_on_its_text()
-> anyhow::Result<()> {
    let w = World::new().await?;
    let project = w.project("/review/confirmed").await?;
    let guessed = w.lesson(project, "Restart after each edit.").await?;
    let confirmed = w.lesson(project, "Clear the cache first.").await?;
    let helps_more = w.lesson(project, "Tag the build.").await?;
    let on_another_text = w.lesson(project, "Name the port.").await?;
    let followed = w.judged((project, guessed), "used", 4, 60).await?;
    w.disputed_by_a_model(&followed).await?;
    w.checked_by_hand(&followed[..3]).await?;
    w.judged((project, helps_more), "used", 2, 60).await?;
    for lesson in [confirmed, helps_more, on_another_text] {
        w.judged((project, lesson), "came_back", 1, 60).await?;
    }
    sqlx::query("UPDATE memory.supplied_items SET item_text = 'Name it.' WHERE lesson_id = $1")
        .bind(on_another_text)
        .execute(w.persist.pool())
        .await?;

    let retired = retired(&w).await?;

    let ids: Vec<i64> = retired.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, [confirmed], "{retired:?}");
    assert!(
        retired[0].1.starts_with(
            "In 1 of the 1 judged sessions given its present text, the session followed it"
        ),
        "{retired:?}"
    );
    w.finish().await
}

#[tokio::test]
async fn an_ignored_lesson_is_retired_unless_a_person_stands_behind_it_or_its_author_is_unknown()
-> anyhow::Result<()> {
    let w = World::new().await?;
    let project = w.project("/review/authors").await?;
    let generated = w.lesson(project, "Sort the rows first.").await?;
    let approved = w.lesson(project, "Run the narrow test.").await?;
    let descendant = w.lesson(project, "When testing, run one test.").await?;
    let typed = w.lesson(project, "Never push on a Friday.").await?;
    let unknown = w.lesson(project, "Paths are relative.").await?;
    let rewritten = w
        .lesson(project, "For these files, use relative paths.")
        .await?;
    let said_again = w.lesson(project, "Write plain words.").await?;
    let misfit = w.lesson(project, "Close the valve.").await?;
    w.approved_by_the_operator(approved).await?;
    rewritten_from(&w, descendant, approved).await?;
    typed_by_the_operator(&w, project, typed).await?;
    saved_by_nobody_known(&w, unknown).await?;
    rewritten_from(&w, rewritten, unknown).await?;
    let ignored = [generated, approved, descendant, typed, unknown, rewritten];
    w.judged_each((project, &ignored), "ignored", 12, 60)
        .await?;
    w.judged((project, said_again), "ignored", 5, 60).await?;
    w.judged((project, said_again), "corrected_anyway", 7, 60)
        .await?;
    w.judged((project, misfit), "not_applicable", 12, 60)
        .await?;

    let retired = retired(&w).await?;

    let ids: Vec<i64> = retired.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, [generated], "{retired:?}");
    let authors: Vec<(i64, String)> = sqlx::query_as(
        "SELECT lesson_id, author FROM memory.lesson_authors($1) ORDER BY lesson_id",
    )
    .bind(&ignored[..])
    .fetch_all(w.persist.pool())
    .await?;
    let person = |id| (id, "person".to_owned());
    assert_eq!(
        authors,
        [
            (generated, "generated".to_owned()),
            person(approved),
            person(descendant),
            person(typed),
            (unknown, "not_recorded".to_owned()),
            (rewritten, "not_recorded".to_owned()),
        ]
    );
    w.finish().await
}
