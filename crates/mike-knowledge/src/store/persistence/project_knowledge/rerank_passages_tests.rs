use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use uuid::Uuid;

use super::tests::document;
use super::{KnowledgeQuery, LocationInput, ScanInput, SourceInput};
use crate::store::operator_turns::vector_to_text_literal;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_project};

const MODEL: &str = "test-model";

fn axis(index: usize) -> Vec<f32> {
    let mut v = vec![0.0; 768];
    v[index] = 1.0;
    v
}

struct Seeded {
    db: TestDbHandle,
    handle: PersistHandle,
    reference: String,
}

async fn seeded() -> anyhow::Result<Seeded> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let handle = db.persist().await?;
    let project = handle
        .knowledge()
        .define_knowledge_project("Passages", Uuid::new_v4())
        .await?;
    let location = handle
        .knowledge()
        .register_project_location(&LocationInput {
            project: project.project_uuid.to_string(),
            machine_uuid: crate::store::persistence::test_support::seed_machine(
                handle.pool(),
                Uuid::new_v4(),
            )
            .await?,
            root_path: "/work".into(),
        })
        .await?;
    let source = handle
        .knowledge()
        .register_knowledge_source(&SourceInput {
            location_uuid: serde_json::from_value(location["location_uuid"].clone())?,
            name: "artifacts".into(),
            root_path: "/work/artifacts".into(),
        })
        .await?;
    handle
        .knowledge()
        .ingest_knowledge_scan(
            serde_json::from_value(source["source_uuid"].clone())?,
            &ScanInput {
                generation: 0,
                documents: vec![document("Cache warmth decisions", "accepted")],
            },
        )
        .await?;
    let found = handle
        .knowledge()
        .search_project_knowledge(&KnowledgeQuery {
            project: project.project_uuid.to_string(),
            query: "cache".into(),
            ..Default::default()
        })
        .await?;
    let reference = found["items"][0]["reference"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("no artifact found: {found}"))?
        .to_owned();
    Ok(Seeded {
        db,
        handle,
        reference,
    })
}

async fn embed_chunks(
    seeded: &Seeded,
    model: &str,
    chunks: &[(&str, usize)],
) -> anyhow::Result<()> {
    let revision: i64 = seeded.reference.trim_start_matches("artifact:").parse()?;
    let state: i64 = sqlx::query_scalar(
        "INSERT INTO memory.knowledge_embedding_state (source_kind, source_id, model_key, completed_at)
         VALUES ('artifact', $1, $2, now()) RETURNING id",
    )
    .bind(revision)
    .bind(model)
    .fetch_one(seeded.handle.pool())
    .await?;
    for (ordinal, (body, axis_index)) in chunks.iter().enumerate() {
        sqlx::query(
            "INSERT INTO memory.knowledge_embedding_chunks (state_id, ordinal, body, embedding)
             VALUES ($1, $2, $3, $4::text::public.vector)",
        )
        .bind(state)
        .bind(i32::try_from(ordinal)?)
        .bind(*body)
        .bind(vector_to_text_literal(&axis(*axis_index)))
        .execute(seeded.handle.pool())
        .await?;
    }
    Ok(())
}

fn query_vector(axis_index: usize, model: &str) -> super::QueryEmbedding {
    (
        vector_to_text_literal(&axis(axis_index)),
        super::ModelKeys::only(model),
        "embedder".to_owned(),
    )
}

fn anywhere(references: &[String]) -> Vec<(String, i64)> {
    references.iter().map(|r| (r.clone(), 0)).collect()
}

async fn close(seeded: Seeded) -> anyhow::Result<()> {
    seeded.handle.pool().close().await;
    seeded.db.cleanup().await
}

#[tokio::test]
async fn rerank_passages_with_a_query_vector_returns_the_nearest_chunk() -> anyhow::Result<()> {
    let seeded = seeded().await?;
    embed_chunks(
        &seeded,
        MODEL,
        &[("intro chunk", 0), ("the cache chunk", 5)],
    )
    .await?;

    let passages = seeded
        .handle
        .knowledge()
        .knowledge_rerank_passages(
            &anywhere(std::slice::from_ref(&seeded.reference)),
            Some(&query_vector(5, MODEL)),
        )
        .await?;

    assert_eq!(
        passages.get(&seeded.reference).map(String::as_str),
        Some("the cache chunk")
    );
    close(seeded).await
}

#[tokio::test]
async fn rerank_passages_without_a_query_vector_returns_the_first_chunk() -> anyhow::Result<()> {
    let seeded = seeded().await?;
    embed_chunks(
        &seeded,
        MODEL,
        &[("intro chunk", 0), ("the cache chunk", 5)],
    )
    .await?;

    let passages = seeded
        .handle
        .knowledge()
        .knowledge_rerank_passages(&anywhere(std::slice::from_ref(&seeded.reference)), None)
        .await?;

    assert_eq!(
        passages.get(&seeded.reference).map(String::as_str),
        Some("intro chunk")
    );
    close(seeded).await
}

#[tokio::test]
async fn rerank_passages_for_another_embedding_model_returns_nothing() -> anyhow::Result<()> {
    let seeded = seeded().await?;
    embed_chunks(&seeded, "old-model", &[("stale chunk", 0)]).await?;

    let passages = seeded
        .handle
        .knowledge()
        .knowledge_rerank_passages(
            &anywhere(std::slice::from_ref(&seeded.reference)),
            Some(&query_vector(0, MODEL)),
        )
        .await?;

    assert!(passages.is_empty());
    close(seeded).await
}

#[tokio::test]
async fn rerank_passages_with_unparseable_or_unembedded_references_returns_nothing()
-> anyhow::Result<()> {
    let seeded = seeded().await?;
    let references: Vec<String> = [
        "artifact:not-a-number",
        "lesson:not-a-uuid",
        "note:",
        "turn:77",
        "work_thread:slug",
        "no-colon",
    ]
    .iter()
    .map(|r| (*r).to_owned())
    .collect();

    let passages = seeded
        .handle
        .knowledge()
        .knowledge_rerank_passages(&anywhere(&references), Some(&query_vector(0, MODEL)))
        .await?;

    assert!(passages.is_empty());
    close(seeded).await
}

async fn turn_with_chunks(
    seeded: &Seeded,
    model: &str,
    chunks: &[(&str, &str, usize)],
) -> anyhow::Result<String> {
    let pool = seeded.handle.pool();
    let project_id =
        crate::store::persistence::test_support::seed_project(pool, "w-passage-turns").await?;
    let session = "00000000-0000-4000-8000-0000000000e1";
    crate::store::persistence::test_support::seed_two_sessions(
        pool,
        session,
        "00000000-0000-4000-8000-0000000000e2",
        project_id,
    )
    .await?;
    crate::store::persistence::test_support::seed_session_turns(pool, session, project_id, 1)
        .await?;
    let turn: i64 =
        sqlx::query_scalar("SELECT id FROM memory.operator_turns WHERE project_id = $1")
            .bind(project_id)
            .fetch_one(pool)
            .await?;
    for (index, (role, text, axis_index)) in chunks.iter().enumerate() {
        sqlx::query(
            "INSERT INTO memory.operator_turn_chunks
                (turn_id, chunk_idx, chunk_role_id, chunk_text, chunk_embedding, embedding_model)
             SELECT $1, $2, cr.id, $3, $4::text::vector, $5
               FROM memory.chunk_roles cr WHERE cr.code = $6",
        )
        .bind(turn)
        .bind(i32::try_from(index)?)
        .bind(*text)
        .bind(vector_to_text_literal(&axis(*axis_index)))
        .bind(model)
        .bind(*role)
        .execute(pool)
        .await?;
    }
    Ok(format!("turn:{turn}"))
}

#[tokio::test]
async fn rerank_passages_for_a_turn_returns_its_chunk_nearest_the_query() -> anyhow::Result<()> {
    let seeded = seeded().await?;
    let turn = turn_with_chunks(
        &seeded,
        "embedder",
        &[
            ("prompt", "get the changes ready", 0),
            ("assistant", "branch feat/ABC-1234-upgrade is ready", 5),
        ],
    )
    .await?;

    let near = seeded
        .handle
        .knowledge()
        .knowledge_rerank_passages(
            &anywhere(std::slice::from_ref(&turn)),
            Some(&query_vector(5, MODEL)),
        )
        .await?;
    let first = seeded
        .handle
        .knowledge()
        .knowledge_rerank_passages(&anywhere(std::slice::from_ref(&turn)), None)
        .await?;

    assert_eq!(
        near.get(&turn).map(String::as_str),
        Some("branch feat/ABC-1234-upgrade is ready")
    );
    assert_eq!(
        first.get(&turn).map(String::as_str),
        Some("get the changes ready")
    );
    close(seeded).await
}

async fn found_behind_nearer_documents(
    kind: &str,
    nearer: i32,
    nearest_first: bool,
) -> anyhow::Result<(Vec<String>, String)> {
    let seeded = seeded().await?;
    embed_chunks(&seeded, MODEL, &[("a long document", 0)]).await?;
    let pool = seeded.handle.pool();
    sqlx::query(
        "INSERT INTO memory.knowledge_embedding_chunks (state_id, ordinal, body, embedding)
         SELECT c.state_id, g.n, c.body, c.embedding
           FROM memory.knowledge_embedding_chunks c, generate_series(1, $1) AS g(n)",
    )
    .bind(nearer - 1)
    .execute(pool)
    .await?;
    let project: i64 = sqlx::query_scalar(
        "SELECT project_id FROM memory.knowledge_embedding_state WHERE reference = $1",
    )
    .bind(&seeded.reference)
    .fetch_one(pool)
    .await?;
    let expected = match kind {
        "memory" => embedded_memory(&seeded).await?,
        _ => embedded_note(pool, project).await?,
    };
    let (literal, _, _) = query_vector(0, MODEL);
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL enable_sort = off")
        .execute(&mut *tx)
        .await?;
    let hits = super::semantic_hits::semantic_hits(
        &mut tx,
        super::semantic_hits::SemanticAsk {
            project_id: project,
            literal: &literal,
            model_keys: &[MODEL.to_owned()],
            model_name: "embedder",
            cut: [0.5, 0.5],
            nearest_first,
            caller: None,
            kinds: Some(&[kind.to_owned()]),
        },
    )
    .await?;
    tx.rollback().await?;
    close(seeded).await?;
    Ok((hits.references, expected))
}

async fn embedded_note(pool: &sqlx::PgPool, project: i64) -> anyhow::Result<String> {
    let session: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now()) RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(project)
    .fetch_one(pool)
    .await?;
    let note: i64 = sqlx::query_scalar(
        "INSERT INTO workspace.session_notes (session_id, title) VALUES ($1, 'warm') RETURNING id",
    )
    .bind(session)
    .fetch_one(pool)
    .await?;
    embed_close_by(pool, "note", note).await
}

async fn embedded_memory(seeded: &Seeded) -> anyhow::Result<String> {
    let pool = seeded.handle.pool();
    let location_uuid: Uuid = sqlx::query_scalar(
        "SELECT location_uuid FROM memory.knowledge_sources WHERE name = 'artifacts'",
    )
    .fetch_one(pool)
    .await?;
    let knowledge = seeded.handle.knowledge();
    let source = knowledge
        .register_knowledge_source(&SourceInput {
            location_uuid,
            name: "claude-memory".into(),
            root_path: "/work/memory".into(),
        })
        .await?;
    let source_uuid: Uuid = serde_json::from_value(source["source_uuid"].clone())?;
    let scan = ScanInput {
        generation: 0,
        documents: vec![document("Keep the cache warm", "accepted")],
    };
    knowledge.ingest_knowledge_scan(source_uuid, &scan).await?;
    let revision: i64 = sqlx::query_scalar(
        "SELECT current_revision FROM memory.knowledge_documents WHERE source_uuid = $1",
    )
    .bind(source_uuid)
    .fetch_one(pool)
    .await?;
    embed_close_by(pool, "artifact", revision).await
}

async fn embed_close_by(pool: &sqlx::PgPool, kind: &str, id: i64) -> anyhow::Result<String> {
    let mut close_by = axis(0);
    close_by[1] = 0.5;
    let reference = sqlx::query_scalar(
        "WITH state AS (
             INSERT INTO memory.knowledge_embedding_state
                 (source_kind, source_id, model_key, completed_at)
             VALUES ($1, $2, $3, now()) RETURNING id, reference
         ), chunk AS (
             INSERT INTO memory.knowledge_embedding_chunks (state_id, ordinal, body, embedding)
             SELECT id, 0, 'warm', $4::text::public.vector FROM state)
         SELECT reference FROM state",
    )
    .bind(kind)
    .bind(id)
    .bind(MODEL)
    .bind(vector_to_text_literal(&close_by))
    .fetch_one(pool)
    .await?;
    Ok(reference)
}

#[tokio::test]
async fn semantic_hits_of_one_kind_are_found_behind_200_nearer_chunks_of_another()
-> anyhow::Result<()> {
    let (found, note) = found_behind_nearer_documents("note", 200, false).await?;
    assert_eq!(found, vec![note]);
    Ok(())
}

#[tokio::test]
async fn semantic_hits_of_one_kind_are_found_behind_1000_nearer_chunks_of_another_nearest_first()
-> anyhow::Result<()> {
    let (found, note) = found_behind_nearer_documents("note", 1000, true).await?;
    assert_eq!(found, vec![note]);
    Ok(())
}

#[tokio::test]
async fn semantic_hits_of_a_memory_are_found_behind_200_nearer_chunks_of_other_documents()
-> anyhow::Result<()> {
    let (found, memory) = found_behind_nearer_documents("memory", 200, false).await?;
    assert_eq!(found, vec![memory]);
    Ok(())
}

async fn embedded_thread(handle: &PersistHandle, body: &str) -> anyhow::Result<i64> {
    let project = seed_project(handle.pool(), &format!("/passages/{}", Uuid::new_v4())).await?;
    let thread: i64 = sqlx::query_scalar(
        "INSERT INTO work.threads (project_id, slug, title) VALUES ($1, 'release', 'Release')
         RETURNING id",
    )
    .bind(project)
    .fetch_one(handle.pool())
    .await?;
    sqlx::query("INSERT INTO work.thread_state (thread_id, tldr) VALUES ($1, $2)")
        .bind(thread)
        .bind(body)
        .execute(handle.pool())
        .await?;
    let state: i64 = sqlx::query_scalar(
        "INSERT INTO memory.knowledge_embedding_state (source_kind, source_id, model_key, completed_at)
         VALUES ('work_thread', $1, $2, now()) RETURNING id",
    )
    .bind(thread)
    .bind(MODEL)
    .fetch_one(handle.pool())
    .await?;
    sqlx::query(
        "INSERT INTO memory.knowledge_embedding_chunks (state_id, ordinal, body, embedding)
         VALUES ($1, 0, $2, $3::text::public.vector)",
    )
    .bind(state)
    .bind(body)
    .bind(vector_to_text_literal(&axis(5)))
    .execute(handle.pool())
    .await?;
    Ok(project)
}

#[tokio::test]
async fn rerank_passages_for_a_work_thread_come_from_the_project_it_was_found_in()
-> anyhow::Result<()> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let handle = db.persist().await?;
    let reference = "work_thread:release".to_owned();
    for body in ["the first project", "the second project"] {
        let project = embedded_thread(&handle, body).await?;
        let passages = handle
            .knowledge()
            .knowledge_rerank_passages(
                &[(reference.clone(), project)],
                Some(&query_vector(5, MODEL)),
            )
            .await?;
        assert_eq!(passages.get(&reference).map(String::as_str), Some(body));
    }
    handle.pool().close().await;
    db.cleanup().await
}
