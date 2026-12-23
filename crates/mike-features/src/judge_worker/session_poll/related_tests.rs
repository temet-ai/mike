use chrono::{Duration, Utc};
use uuid::Uuid;

use super::digest::JudgeVerdict;
use super::related::fetch_related_contexts;
use super::verdict_write::write_knowledge;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::operator_turns::vector_to_text_literal;
use crate::store::persistence::session_embeddings::SessionEmbeddingWrite;
use crate::store::persistence::test_support::{TestDb, seed_project, seed_session_turns};

const MODEL: &str = "related-test-model";

struct Vectors {
    work: f32,
    overview: f32,
}

fn unit(degrees: f32) -> Vec<f32> {
    let mut vector = vec![0.0_f32; 768];
    vector[0] = degrees.to_radians().cos();
    vector[1] = degrees.to_radians().sin();
    vector
}

async fn session(persist: &PersistHandle, project: i64, at: Vectors) -> anyhow::Result<Uuid> {
    let uuid = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen, overview)
         VALUES ($1, $2, now(), now(), 'The judge wrote this')",
    )
    .bind(uuid)
    .bind(project)
    .execute(persist.pool())
    .await?;
    seed_session_turns(persist.pool(), &uuid.to_string(), project, 1).await?;
    sqlx::query(
        "INSERT INTO memory.operator_turn_chunks
             (turn_id, chunk_idx, chunk_role_id, chunk_text, chunk_embedding, embedding_model)
         SELECT t.id, 0, r.id, 'work', $2::text::vector, $3
           FROM memory.operator_turns t
           JOIN sessions.sessions s ON s.id = t.session_id
           JOIN memory.chunk_roles r ON r.code = 'prompt'
          WHERE s.session_uuid = $1",
    )
    .bind(uuid)
    .bind(vector_to_text_literal(&unit(at.work)))
    .bind(MODEL)
    .execute(persist.pool())
    .await?;
    persist
        .knowledge()
        .upsert_session_embedding(SessionEmbeddingWrite {
            session_id: uuid,
            embedding: &unit(at.overview),
            model: MODEL,
            source: "overview",
            chunk_count: 1,
            source_updated_at: Utc::now() + Duration::seconds(1),
        })
        .await?;
    Ok(uuid)
}

#[tokio::test]
async fn related_by_centroid_picks_the_session_that_did_the_same_work() -> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = server.acquire_shared().await?;
    let persist = db.persist().await?;
    let project = seed_project(persist.pool(), &format!("/related/{}", Uuid::new_v4())).await?;
    let judged = session(
        &persist,
        project,
        Vectors {
            work: 0.0,
            overview: 0.0,
        },
    )
    .await?;
    let same_work = session(
        &persist,
        project,
        Vectors {
            work: 5.0,
            overview: 120.0,
        },
    )
    .await?;
    session(
        &persist,
        project,
        Vectors {
            work: 120.0,
            overview: 5.0,
        },
    )
    .await?;

    let (ids, contexts) = fetch_related_contexts(&persist, judged, &judged.to_string(), true).await;

    assert_eq!(ids, [same_work]);
    assert!(contexts[0].similarity > 0.99);
    db.cleanup().await
}

#[tokio::test]
async fn related_by_centroid_is_recorded_beside_the_references() -> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = server.acquire_shared().await?;
    let persist = db.persist().await?;
    let project = seed_project(persist.pool(), &format!("/related/{}", Uuid::new_v4())).await?;
    let at = Vectors {
        work: 0.0,
        overview: 0.0,
    };
    let judged = session(&persist, project, at).await?;
    let verdict = JudgeVerdict {
        outcome: "success".into(),
        quality_score: 1.0,
        quality_unknown: false,
        rationale: String::new(),
        overview: String::new(),
        topics: Vec::new(),
        learnings: Vec::new(),
    };

    write_knowledge(&persist, judged, &judged.to_string(), &verdict, &[], None).await;

    let related_by: Option<String> =
        sqlx::query_scalar("SELECT related_by FROM memory.session_knowledge WHERE session_id = $1")
            .bind(judged)
            .fetch_one(persist.pool())
            .await?;
    assert_eq!(related_by.as_deref(), Some("centroid"));
    db.cleanup().await
}
