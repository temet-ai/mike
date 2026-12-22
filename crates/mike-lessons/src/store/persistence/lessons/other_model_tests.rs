use crate::store::persistence::lessons::NewLessonWrite;
use crate::store::persistence::lessons::reads::SimilarLessonsQuery;
use crate::store::persistence::lessons::write_time::NeighbourSearch;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{PersistHandle, test_support};

const MODEL_A: &str = "model-a";
const MODEL_B: &str = "model-b";

fn unit_vector() -> Vec<f32> {
    let mut vector = vec![0.0_f32; 768];
    vector[0] = 1.0;
    vector
}

async fn daily_lesson(
    handle: &PersistHandle,
    project: i64,
    text: &str,
    model: &str,
) -> anyhow::Result<i64> {
    let id = handle
        .lessons()
        .create_lesson_with_topic(NewLessonWrite {
            project_id: project,
            kind: "convention",
            text,
            topic: None,
            source_turn_id: None,
            agent_id: None,
            session_db_id: None,
            request_id: None,
        })
        .await?
        .id;
    handle
        .lessons()
        .seed_daily(id, &unit_vector(), model)
        .await?;
    Ok(id)
}

#[tokio::test]
async fn candidate_pairs_other_model_lesson_not_paired() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let mixed = test_support::seed_project(handle.pool(), "pairs-mixed-models").await?;
    let same = test_support::seed_project(handle.pool(), "pairs-one-model").await?;
    daily_lesson(&handle, mixed, "Run the narrow check first", MODEL_A).await?;
    daily_lesson(
        &handle,
        mixed,
        "Commit after the narrow check passes",
        MODEL_B,
    )
    .await?;
    let first = daily_lesson(&handle, same, "Keep each change small", MODEL_A).await?;
    let second = daily_lesson(&handle, same, "Ship small changes often", MODEL_A).await?;

    let across = handle
        .lessons()
        .find_candidate_relation_pairs(mixed, 0.5, MODEL_A)
        .await?;
    let within = handle
        .lessons()
        .find_candidate_relation_pairs(same, 0.5, MODEL_A)
        .await?;

    assert!(across.is_empty());
    let pair_ids: Vec<(i64, i64)> = within
        .iter()
        .map(|pair| (pair.lesson_a_id, pair.lesson_b_id))
        .collect();
    assert_eq!(pair_ids, vec![(first.min(second), first.max(second))]);
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn find_similar_lessons_other_model_excluded() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let project = test_support::seed_project(handle.pool(), "similar-mixed-models").await?;
    let current = daily_lesson(&handle, project, "Run the narrow check first", MODEL_A).await?;
    let other = daily_lesson(&handle, project, "Commit after the check passes", MODEL_B).await?;

    let found = handle
        .lessons()
        .find_similar_lessons(
            &mut *handle.pool().acquire().await?,
            SimilarLessonsQuery {
                project_id: project,
                embedding: &unit_vector(),
                embedding_model: MODEL_A,
                agent_id: None,
                limit: 10,
                exclude_id: 0,
            },
        )
        .await?;

    let ids: Vec<i64> = found.iter().map(|lesson| lesson.id).collect();
    assert_eq!(ids, vec![current]);
    assert!(!ids.contains(&other));
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn find_lesson_neighbours_other_model_excluded() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let project = test_support::seed_project(handle.pool(), "neighbours-mixed-models").await?;
    let current = daily_lesson(&handle, project, "Run the narrow check first", MODEL_A).await?;
    let other = daily_lesson(&handle, project, "Commit after the check passes", MODEL_B).await?;

    let found = handle
        .lessons()
        .find_lesson_neighbours(NeighbourSearch {
            project_id: project,
            embedding: &unit_vector(),
            embedding_model: MODEL_A,
            stage_role: None,
            max_distance: 0.25,
            limit: 10,
        })
        .await?;

    let ids: Vec<i64> = found.iter().map(|lesson| lesson.id).collect();
    assert_eq!(ids, vec![current]);
    assert!(!ids.contains(&other));
    db.cleanup().await?;
    Ok(())
}
