use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::*;
use crate::api::test_support::BlockedModel;
use crate::llm::OpenRouterClient;
use crate::settings::SettingsOverlay;
use crate::store::persistence::lessons::NewLessonWrite;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_project};

struct Fixture {
    db: TestDbHandle,
    persist: PersistHandle,
    project: i64,
    session: Uuid,
    session_id: i64,
    lesson: i64,
}

impl Fixture {
    async fn boot() -> anyhow::Result<Self> {
        let db = acquire_ephemeral_db()
            .await?
            .ok_or_else(|| anyhow::anyhow!("test DB required"))?;
        let persist = db.persist().await?;
        let session = Uuid::new_v4();
        let project = seed_project(persist.pool(), &format!("/test/topic/{session}")).await?;
        let session_id = sqlx::query_scalar(
            "INSERT INTO sessions.sessions(session_uuid, project_id, project_resolution, kind, first_seen, last_seen)
             VALUES ($1, $2, 'operator', 'interactive', now(), now()) RETURNING id",
        )
        .bind(session)
        .bind(project)
        .fetch_one(persist.pool())
        .await?;
        let lesson = persist
            .lessons()
            .create_lesson_with_topic(NewLessonWrite {
                project_id: project,
                kind: "convention",
                text: "Tag releases before deployment",
                topic: Some("deploying"),
                source_turn_id: None,
                agent_id: None,
                session_db_id: None,
                request_id: None,
            })
            .await?
            .id;
        Ok(Self {
            db,
            persist,
            project,
            session,
            session_id,
            lesson,
        })
    }

    async fn gather(&self, env: &DecisionEnv) -> Option<super::super::Gathered> {
        super::super::gather_lessons_for_topics(
            &self.persist,
            self.project,
            &["deploy".to_owned()],
            &super::super::RecallInjectorConfig {
                enabled: true,
                max_lessons_per_topic: 5,
            },
            Some((env, &self.session.to_string(), "preparing a release", None)),
        )
        .await
    }

    async fn unknown_while_blocked(&self, env: &DecisionEnv) -> Option<Vec<String>> {
        let gathered = self.gather(env).await?;
        gathered.rows.is_empty().then_some(gathered.unknown)
    }
}

#[tokio::test]
async fn proxy_lookup_while_model_blocked_returns_and_later_consumes_mapping() -> anyhow::Result<()>
{
    let f = Fixture::boot().await?;
    let server = BlockedModel::start(
        200,
        json!({
            "model": "typesafe/jev-1.14",
            "answers": {"typed_0": {"type": "choice", "choice": "deploying",
                "probabilities": {"deploying": 0.9, "none": 0.1}}},
            "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
        }),
    )
    .await?;
    let client = OpenRouterClient::new(
        "sk-test".to_owned(),
        "typesafe/jev-1.14".to_owned(),
        Some(server.base.clone()),
        None,
    )?;
    let env = DecisionEnv::new(
        client,
        f.persist.clone(),
        true,
        Arc::new(SettingsOverlay::default()),
    );
    let told = Some(vec!["deploy".to_owned()]);
    assert_eq!(f.unknown_while_blocked(&env).await, told);
    tokio::time::timeout(Duration::from_secs(10), server.started()).await?;
    for _ in 0..3 {
        assert_eq!(f.unknown_while_blocked(&env).await, told);
    }
    assert_eq!(server.calls(), 1);
    server.release();
    let gathered = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(gathered) = f.gather(&env).await
                && !gathered.rows.is_empty()
            {
                break gathered;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?;
    assert!(gathered.rows.iter().any(|row| row.id == f.lesson));
    assert!(gathered.topics.iter().any(|topic| topic == "deploying"));
    assert!(gathered.unknown.is_empty(), "{:?}", gathered.unknown);
    assert_eq!(server.calls(), 1);
    let recorded: Option<i64> = sqlx::query_scalar(
        "SELECT session_id FROM decisions.records WHERE point = 'recall_topic' AND session_id = $1 LIMIT 1",
    ).bind(f.session_id).fetch_optional(f.persist.pool()).await?.flatten();
    assert_eq!(recorded, Some(f.session_id));
    f.db.cleanup().await?;
    Ok(())
}
