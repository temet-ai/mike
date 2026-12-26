use super::world::World;
use crate::project_review::assessment::Decision;
use crate::project_review::test_support::decide_all;

const DISPUTED: &str = "Restart the service after each edit.";

async fn stands_in_a_file(w: &World, project: i64, path: &str, text: &str) -> anyhow::Result<()> {
    sqlx::query(
        "WITH place AS (
             INSERT INTO projects.locations (project_id, machine_uuid, root_path)
             VALUES ($1, $2, '/review/withdrawal') RETURNING location_uuid
         ), source AS (
             INSERT INTO memory.knowledge_sources (location_uuid, name, root_kind, rel_root)
             SELECT location_uuid, 'instructions', 'checkout', '' FROM place RETURNING source_uuid
         ), document AS (
             INSERT INTO memory.knowledge_documents (source_uuid, relative_path)
             SELECT source_uuid, $3 FROM source RETURNING document_uuid
         )
         INSERT INTO memory.knowledge_revisions (document_uuid, title, body, content_hash, kind)
         SELECT document_uuid, $3, '- ' || $4 || ' Then look at the log.', md5($4), 'instructions'
           FROM document",
    )
    .bind(project)
    .bind(w.executor.machine)
    .bind(path)
    .bind(text)
    .execute(w.persist.pool())
    .await?;
    sqlx::query(
        "UPDATE memory.knowledge_documents d SET current_revision = r.id
           FROM memory.knowledge_revisions r WHERE r.document_uuid = d.document_uuid",
    )
    .execute(w.persist.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn a_disputed_lesson_is_retired_and_its_copies_are_named() -> anyhow::Result<()> {
    let w = World::new().await?;
    let project = w.project("/review/withdrawal").await?;
    let disputed = w.lesson(project, DISPUTED).await?;
    let guessed = w
        .lesson(project, "Clear the cache before each build.")
        .await?;
    stands_in_a_file(&w, project, "AGENTS.md", DISPUTED).await?;
    w.judged((project, disputed), "used", 18, 900).await?;
    let mut cited = w.judged((project, disputed), "came_back", 1, 800).await?;
    let followed = w.judged((project, guessed), "used", 1, 800).await?;
    w.disputed_by_a_model(&followed).await?;
    cited.extend(followed);
    w.local.next(move |user| {
        let mut answer = decide_all(user, Decision::Withdraw);
        for lesson in &mut answer.lessons {
            lesson.evidence.clone_from(&cited);
        }
        Ok(answer)
    });

    let accepted = w.accepted(project).await?;

    assert!(
        accepted.result.contains("withdrawn 1,"),
        "{}",
        accepted.result
    );
    let request = w.local.last();
    assert!(
        request.contains("judged 19, used 19, corrected 1,"),
        "a followed and corrected session counts as both: {request}"
    );
    assert!(request.contains("Quote: No, not like that.") && !request.contains("a guess"));
    let retired: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, retired_kind FROM memory.lessons
          WHERE retired_at IS NOT NULL AND archived_at IS NULL",
    )
    .fetch_all(w.persist.pool())
    .await?;
    assert_eq!(retired, [(disputed, "outcome".to_owned())]);
    let saved = w.saved(project).await?;
    let finding = |start: String| {
        saved
            .findings
            .iter()
            .find(|finding| finding.point.starts_with(&start))
    };
    let copies = finding(format!("L{disputed} is withdrawn"));
    assert!(
        copies.is_some_and(|finding| finding.detail == "AGENTS.md"),
        "{:?}",
        saved.findings
    );
    assert!(finding(format!("L{guessed} should be withdrawn")).is_some());
    w.finish().await
}
