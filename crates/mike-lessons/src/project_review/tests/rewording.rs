use super::world::World;
use crate::lesson_cache::SessionAudience;
use crate::lesson_worker::LessonCache;
use crate::lesson_worker::refresh::refresh_lesson_cache_inner;
use crate::lesson_worker::session_consolidation_tests::fixtures::{
    embedding_service_returning, unit_vec,
};
use crate::project_review::assessment::Decision;
use crate::project_review::test_support::{decide_all, lessons, to_decide};

const NEW_TEXT: &str = "When a migration adds an index, build it concurrently.";

async fn already_reworded_twice(w: &World, project: i64) -> anyhow::Result<i64> {
    let texts = ["First text.", "Second text.", "Third text of the chain."].map(str::to_owned);
    let chain = lessons(&w.persist, project, &texts).await?;
    sqlx::query(
        "WITH old AS (
             UPDATE memory.lessons SET stage_id = 4, archived_at = now(), archived_reason_id =
                    (SELECT id FROM memory.lesson_archived_reasons WHERE code = 'superseded')
              WHERE id = ANY($1[1:2])
         )
         INSERT INTO memory.lesson_relations
             (from_lesson_id, to_lesson_id, kind_id, method_id, status_id, detector_version,
              decided_at, decided_by)
         SELECT $1[n + 1], $1[n], k.id, m.id, s.id, 'test', now(), 'project_review'
           FROM generate_series(1, 2) AS n, memory.lesson_relation_kinds k,
                memory.lesson_relation_methods m, memory.lesson_relation_statuses s
          WHERE k.code = 'supersedes' AND m.code = 'rewritten' AND s.code = 'confirmed'",
    )
    .bind(&chain)
    .execute(w.persist.pool())
    .await?;
    Ok(chain[2])
}

async fn unattended_texts(w: &World, project: i64) -> Vec<(i64, String)> {
    let cache = LessonCache::default();
    refresh_lesson_cache_inner(&w.persist, &cache).await;
    cache
        .load_full()
        .for_project(Some(project))
        .iter()
        .filter(|lesson| SessionAudience::Unattended.admits(lesson))
        .map(|lesson| (lesson.id, lesson.text.clone()))
        .collect()
}

fn reword_all(w: &World) {
    w.local.next(|user| {
        let mut answer = decide_all(user, Decision::Reword);
        for lesson in &mut answer.lessons {
            lesson.text = NEW_TEXT.to_owned();
        }
        Ok(answer)
    });
}

#[tokio::test]
async fn a_rewording_is_served_and_followed_up() -> anyhow::Result<()> {
    let mut w = World::new().await?;
    let project = w.project("/review/reword").await?;
    let weak = w.lesson(project, "Build indexes concurrently.").await?;
    let operators = w.lesson(project, "The operator's own words.").await?;
    let thrice = already_reworded_twice(&w, project).await?;
    sqlx::query(
        "UPDATE memory.lessons l SET source_id = (SELECT id FROM memory.lesson_sources WHERE code = 'operator')
          WHERE l.id = $1",
    )
    .bind(operators)
    .execute(w.persist.pool())
    .await?;
    sqlx::query(
        "UPDATE memory.lessons SET placement_id = 4, placed_at = now(), placement_reason = 'a fact'
          WHERE id = $1",
    )
    .bind(weak)
    .execute(w.persist.pool())
    .await?;
    for lesson in [weak, operators, thrice] {
        w.judged((project, lesson), "not_applicable", 12, 900)
            .await?;
    }

    reword_all(&w);
    w.accepted(project).await?;
    let saved = w.saved(project).await?;
    let entry = saved.lessons.iter().find(|entry| entry.id == weak);
    assert!(
        entry.is_some_and(|e| e.decision == Decision::Watch && e.note.is_some()),
        "without an embedder it is watched: {entry:?}"
    );
    let points: Vec<&str> = saved.findings.iter().map(|f| f.point.as_str()).collect();
    assert!(
        points
            .iter()
            .any(|p| p.starts_with(&format!("L{operators} ")) && p.contains("operator"))
    );
    assert!(
        points
            .iter()
            .any(|p| p.starts_with(&format!("L{thrice} ")) && p.contains("twice"))
    );

    let (_server, embedding) = embedding_service_returning(unit_vec(0)).await;
    w.embedding = embedding;
    w.judged((project, weak), "not_applicable", 20, 800).await?;
    reword_all(&w);
    let accepted = w.accepted(project).await?;
    assert_eq!(accepted.reworded.len(), 1);
    let (old, new) = accepted.reworded[0];
    assert_eq!(old, weak);
    let served = unattended_texts(&w, project).await;
    assert!(served.contains(&(new, NEW_TEXT.to_owned())), "{served:?}");
    assert!(served.iter().all(|(id, _)| *id != weak));
    assert!(
        served
            .iter()
            .any(|(id, text)| *id == thrice && text.starts_with("Third"))
    );
    let kept: (Option<i16>, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT placement_id, placement_reason, audience FROM memory.lessons WHERE id = $1",
    )
    .bind(new)
    .fetch_one(w.persist.pool())
    .await?;
    assert_eq!(kept, (Some(4), Some("a fact".into()), Some("any".into())));

    w.judged((project, new), "used", 21, 700).await?;
    w.local.next(|user| Ok(decide_all(user, Decision::Keep)));
    w.accepted(project).await?;
    let request = w.local.last();
    assert_eq!(to_decide(&request), [new]);
    assert!(request.contains("judged 21, used 21"));
    assert!(request.contains(&format!(
        "Reworded from L{weak} (judged 32, used 0, corrected 0, ignored 0, not applicable 32): Build indexes concurrently."
    )));

    w.finish().await
}

#[tokio::test]
async fn rules_file_lesson_is_taken_out_and_not_reworded() -> anyhow::Result<()> {
    let w = World::new().await?;
    let project = w.project("/review/rules-file").await?;
    let weak = w.lesson(project, "Build indexes concurrently.").await?;
    sqlx::query(
        "INSERT INTO memory.lesson_routes (lesson_id, project_id, route, revision)
         VALUES ($1, $2, 'standing', 1)",
    )
    .bind(weak)
    .bind(project)
    .execute(w.persist.pool())
    .await?;
    w.judged((project, weak), "not_applicable", 20, 900).await?;
    let before = w.count("SELECT count(*) FROM memory.lessons").await?;

    reword_all(&w);
    let accepted = w.accepted(project).await?;

    assert!(accepted.reworded.is_empty());
    assert!(
        accepted.result.contains("kept 0,")
            && accepted.result.contains("taken out of the rules file 1"),
        "{}",
        accepted.result
    );
    assert_eq!(
        w.count("SELECT count(*) FROM memory.lessons").await?,
        before
    );
    let saved = w.saved(project).await?;
    let entry = saved.lessons.iter().find(|entry| entry.id == weak);
    assert!(
        entry.is_some_and(|e| e.decision == Decision::Keep && e.prompt_only),
        "{entry:?}"
    );
    assert!(saved.render().contains("(taken out of the rules file)"));
    let (route, only_for_prompts): (String, bool) = sqlx::query_as(
        "SELECT route, prompt_only_at IS NOT NULL FROM memory.lesson_routes WHERE lesson_id = $1",
    )
    .bind(weak)
    .fetch_one(w.persist.pool())
    .await?;
    assert_eq!(
        (route.as_str(), only_for_prompts),
        ("standing", true),
        "the file keeps it until the next promotion"
    );
    w.finish().await
}

#[tokio::test]
async fn two_repeating_lessons_are_joined_into_one_that_replaces_both() -> anyhow::Result<()> {
    let mut w = World::new().await?;
    let project = w.project("/review/join").await?;
    let first = w.lesson(project, "Build indexes concurrently.").await?;
    let second = w.lesson(project, "An index is built concurrently.").await?;
    sqlx::query(
        "INSERT INTO memory.lesson_relations
             (from_lesson_id, to_lesson_id, kind_id, method_id, status_id, detector_version,
              evidence_json)
         SELECT $2, $1, k.id, m.id, s.id, 'test', '{\"jev_probability\": 0.95}'
           FROM memory.lesson_relation_kinds k, memory.lesson_relation_methods m,
                memory.lesson_relation_statuses s
          WHERE k.code = 'refines' AND m.code = 'adjudicated' AND s.code = 'proposed'",
    )
    .bind(first)
    .bind(second)
    .execute(w.persist.pool())
    .await?;
    let (_server, embedding) = embedding_service_returning(unit_vec(0)).await;
    w.embedding = embedding;
    w.judged((project, first), "ignored", 21, 900).await?;
    w.local.next(move |user| {
        let mut answer = decide_all(user, Decision::Join);
        for lesson in &mut answer.lessons {
            lesson.with = second;
            lesson.text = NEW_TEXT.to_owned();
        }
        Ok(answer)
    });
    let accepted = w.accepted(project).await?;
    assert!(
        w.local
            .last()
            .contains(&format!("States the same rule as L{second}"))
    );
    let [(from_first, new), (from_second, also)] = accepted.reworded[..] else {
        anyhow::bail!("not two replaced lessons: {:?}", accepted.reworded);
    };
    assert_eq!((from_first, from_second, also), (first, second, new));
    assert_eq!(
        unattended_texts(&w, project).await,
        [(new, NEW_TEXT.to_owned())]
    );
    let saved = w.saved(project).await?;
    let replaced: Vec<_> = saved
        .lessons
        .iter()
        .map(|entry| {
            (
                entry.id,
                entry.decision,
                entry.joined_with,
                entry.replacement,
            )
        })
        .collect();
    let joined = |old, with| (old, Decision::Reword, Some(with), Some(new));
    assert_eq!(replaced, [joined(first, second), joined(second, first)]);

    w.judged((project, new), "not_applicable", 21, 700).await?;
    w.accepted(project).await?;
    assert!(
        !w.local.last().contains("twice in a row"),
        "a join counts as one rewording"
    );
    w.finish().await
}

#[tokio::test]
async fn a_lesson_every_project_gets_is_not_joined_with_one_of_this_project() -> anyhow::Result<()>
{
    let w = World::new().await?;
    let project = w.project("/review/reach").await?;
    let own = w.lesson(project, "Build indexes concurrently.").await?;
    let shared = w.lesson(project, "An index is built concurrently.").await?;
    sqlx::query("UPDATE memory.lessons SET topic = 'shared:indexes' WHERE id = $1")
        .bind(shared)
        .execute(w.persist.pool())
        .await?;
    w.judged_each((project, &[own, shared]), "ignored", 21, 900)
        .await?;
    w.local.next(move |user| {
        let mut answer = decide_all(user, Decision::Join);
        answer.lessons[0].with = shared;
        answer.lessons[0].text = NEW_TEXT.to_owned();
        Ok(answer)
    });
    let accepted = w.accepted(project).await?;
    assert!(accepted.reworded.is_empty(), "{:?}", accepted.reworded);
    let saved = w.saved(project).await?;
    assert!(
        saved
            .findings
            .iter()
            .any(|f| f.point.contains("given to different sessions"))
    );
    w.finish().await
}
