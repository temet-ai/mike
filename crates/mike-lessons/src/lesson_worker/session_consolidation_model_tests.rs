use super::consolidate_project;
use crate::analysis::embeddings::VerifiedRecord;
use crate::analysis::{EmbeddingConfig, EmbeddingService};
use crate::lesson_worker::session_consolidation_tests::fixtures::unit_vec;
use crate::store::persistence::lessons::NewLessonWrite;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{PersistHandle, test_support};
use serde_json::json;
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const MODEL_A: &str = "model-a";
const MODEL_B: &str = "model-b";

async fn lesson(handle: &PersistHandle, project: i64, text: &str) -> anyhow::Result<i64> {
    Ok(handle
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
        .id)
}

fn verify_model(embedding: &EmbeddingService, model: &str) {
    embedding.apply_setting("embedding.model", &json!(model));
    embedding.record_verified(VerifiedRecord {
        record_id: if model == MODEL_A { 1 } else { 2 },
        model: model.to_owned(),
        url: embedding.url(),
        chunk_max_chars: embedding.chunk_max_chars(),
        dim: 768,
    });
}

async fn switching_service() -> (MockServer, EmbeddingService) {
    let server = MockServer::start().await;
    let embedding = EmbeddingService::new(&EmbeddingConfig {
        enabled: true,
        url: server.uri(),
        model: MODEL_A.to_owned(),
        ..Default::default()
    });
    embedding.attach_record_gate();
    verify_model(&embedding, MODEL_A);
    let during_request = embedding.clone();
    Mock::given(method("POST"))
        .and(path("/embeddings"))
        .and(body_partial_json(json!({"model": MODEL_A})))
        .respond_with(move |_: &Request| {
            verify_model(&during_request, MODEL_B);
            ResponseTemplate::new(200).set_body_json(json!({"data": [{"embedding": unit_vec(0)}]}))
        })
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/embeddings"))
        .and(body_partial_json(json!({"model": MODEL_B})))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"data": [{"embedding": unit_vec(0)}]})),
        )
        .expect(1)
        .mount(&server)
        .await;
    (server, embedding)
}

#[tokio::test]
async fn consolidation_model_changes_between_lessons_queries_and_stores_each_vectors_model()
-> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let project = test_support::seed_project(handle.pool(), "consolidation-model-change").await?;
    let neighbour_a = lesson(&handle, project, "Prior lesson on model A").await?;
    let neighbour_b = lesson(&handle, project, "Prior lesson on model B").await?;
    for (id, model) in [(neighbour_a, MODEL_A), (neighbour_b, MODEL_B)] {
        handle
            .lessons()
            .promote_lesson_to_daily(id, &unit_vec(0), model)
            .await?;
    }
    let first = lesson(&handle, project, "First raw lesson").await?;
    let second = lesson(&handle, project, "Second raw lesson").await?;
    let run = handle
        .lessons()
        .start_consolidation_run("session", "manual")
        .await?;
    let (server, embedding) = switching_service().await;

    let outcome = consolidate_project(&handle, &embedding, project, 0.85, Some(run)).await;

    assert!(!outcome.hard_failure);
    assert!(!outcome.embed_call_failed);
    let lesson_ids = [first, second];
    let mut rows = sqlx::query!(
        r#"SELECT l.embedding_model AS "lesson_model?",
                  a.embedding_model AS "audit_model?",
                  a.counterpart_lesson_id AS "counterpart_lesson_id?"
           FROM memory.consolidation_actions a
           JOIN memory.lessons l ON l.id = a.lesson_id
          WHERE a.run_id = $1 AND a.lesson_id = ANY($2)
          ORDER BY a.id"#,
        run,
        &lesson_ids[..],
    )
    .fetch_all(handle.pool())
    .await?
    .into_iter()
    .map(|row| (row.lesson_model, row.audit_model, row.counterpart_lesson_id))
    .collect::<Vec<_>>();
    rows.sort();
    assert_eq!(
        rows,
        vec![
            (
                Some(MODEL_A.to_owned()),
                Some(MODEL_A.to_owned()),
                Some(neighbour_a)
            ),
            (
                Some(MODEL_B.to_owned()),
                Some(MODEL_B.to_owned()),
                Some(neighbour_b)
            ),
        ]
    );
    server.verify().await;
    db.cleanup().await
}
