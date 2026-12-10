use chrono::{DateTime, Duration, SubsecRound, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use super::super::embedding::SessionEmbeddingWrite;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};

fn unit(angle_deg: f32) -> Vec<f32> {
    let mut v = vec![0.0_f32; 768];
    let rad = angle_deg.to_radians();
    v[0] = rad.cos();
    v[1] = rad.sin();
    v
}

async fn session(
    pool: &PgPool,
    project: i64,
    last_seen: DateTime<Utc>,
    heartbeat: Option<DateTime<Utc>>,
) -> anyhow::Result<Uuid> {
    let uuid = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sessions.sessions
            (session_uuid, project_id, title, first_seen, last_seen, last_heartbeat_at)
         VALUES ($1, $2, 'read', $3, $3, $4)",
    )
    .bind(uuid)
    .bind(project)
    .bind(last_seen)
    .bind(heartbeat)
    .execute(pool)
    .await?;
    Ok(uuid)
}

#[tokio::test]
async fn session_embeddings_read_last_active_orders_by_lifecycle() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let persist = db.persist().await?;
    let pool = PgPool::connect(&db.database_url).await?;
    let project = seed_project(&pool, &format!("/read-last-active/{}", Uuid::new_v4())).await?;
    let now = Utc::now().trunc_subsecs(6);
    let heartbeat = now - Duration::minutes(1);
    let stale = session(&pool, project, now - Duration::days(10), Some(heartbeat)).await?;
    let recent = session(&pool, project, now - Duration::days(1), None).await?;
    let middle = session(&pool, project, now - Duration::days(5), None).await?;
    for (id, angle) in [(stale, 0.0), (recent, 10.0), (middle, 20.0)] {
        persist
            .knowledge()
            .upsert_session_embedding(SessionEmbeddingWrite {
                session_id: id,
                embedding: &unit(angle),
                model: "read-last-active",
                source: "centroid",
                chunk_count: 1,
                source_updated_at: now,
            })
            .await?;
    }

    let (nodes, _) = persist
        .knowledge()
        .project_session_graph(project, 2, -1.0, 5)
        .await?;
    let ids: Vec<Uuid> = nodes.iter().map(|n| n.session_id).collect();
    assert_eq!(ids, vec![stale, recent]);
    assert_eq!(nodes[0].last_active_at, heartbeat);
    assert_eq!(nodes[1].last_active_at, now - Duration::days(1));

    for same_project in [false, true] {
        let near = persist
            .knowledge()
            .nearest_sessions(recent, 10, same_project, -1.0)
            .await?;
        let found = near
            .iter()
            .find(|n| n.session_id == stale)
            .ok_or_else(|| anyhow::anyhow!("stale session missing, same_project={same_project}"))?;
        assert_eq!(found.last_active_at, heartbeat);
    }
    Ok(())
}
