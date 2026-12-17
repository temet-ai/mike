use super::world::World;
use crate::lesson_cache::SessionAudience;
use crate::lesson_worker::LessonCache;
use crate::lesson_worker::refresh::refresh_lesson_cache_inner;
use crate::lesson_worker::session_consolidation_tests::fixtures::{
    embedding_service_returning, unit_vec,
};
use crate::project_review::assessment::Decision;
use crate::project_review::test_support::{decide_all, to_decide};

const NEW_TEXT: &str = "When a migration adds an index, build it concurrently.";

async fn already_reworded_twice(w: &World, project: i64) -> anyhow::Result<i64> {
    let mut newest = w.lesson(project, "First text of the chain.").await?;
    for text in ["Second text.", "Third text of the chain."] {
        let next = w.lesson(project, text).await?;
        sqlx::query(
            "WITH old AS (
                 UPDATE memory.lessons SET stage_id = 4, archived_at = now(), archived_reason_id =
                        (SELECT id FROM memory.lesson_archived_reasons WHERE code = 'superseded')
                  WHERE id = $2
             )
             INSERT INTO memory.lesson_relations
                 (from_lesson_id, to_lesson_id, kind_id, method_id, status_id, detector_version,
                  decided_at, decided_by)
             SELECT $1, $2, k.id, m.id, s.id, 'test', now(), 'project_review'
               FROM memory.lesson_relation_kinds k, memory.lesson_relation_methods m,
                    memory.lesson_relation_statuses s
              WHERE k.code = 'supersedes' AND m.code = 'rewritten' AND s.code = 'confirmed'",
        )
        .bind(next)
        .bind(newest)
        .execute(w.persist.pool())
        .await?;
        newest = next;
    }
    Ok(newest)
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
