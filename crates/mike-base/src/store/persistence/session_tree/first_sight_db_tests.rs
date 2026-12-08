use uuid::Uuid;

use super::admit::{SightedVia, Sighting, admit};
use super::tree_fixture::{Fixture, sighting};
use crate::session_state::FirstSight;
use crate::workspace::RegisteredVia;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
struct Facts {
    kind: Option<String>,
    kind_rule: Option<String>,
    client: Option<String>,
    client_version: Option<String>,
    permission_mode: Option<String>,
}

async fn facts(fx: &Fixture, session: Uuid) -> anyhow::Result<Option<Facts>> {
    Ok(sqlx::query_as::<_, Facts>(
        "SELECT kind, kind_rule, client, client_version, permission_mode
           FROM sessions.sessions WHERE session_uuid = $1",
    )
    .bind(session)
    .fetch_optional(fx.handle.pool())
    .await?)
}

async fn first_contexts(fx: &Fixture, session: Uuid) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM state.session_contexts c
           JOIN sessions.sessions s ON s.id = c.session_id
          WHERE s.session_uuid = $1 AND c.cause = 'first' AND c.reported_by = 'first_sight'
            AND c.began_at = s.first_seen",
    )
    .bind(session)
    .fetch_one(fx.handle.pool())
    .await?)
}

async fn xmin(fx: &Fixture, session: Uuid) -> anyhow::Result<String> {
    Ok(
        sqlx::query_scalar("SELECT xmin::text FROM sessions.sessions WHERE session_uuid = $1")
            .bind(session)
            .fetch_one(fx.handle.pool())
            .await?,
    )
}

fn cli(version: &str) -> FirstSight {
    FirstSight {
        client: Some("claude_code".to_owned()),
        client_version: Some(version.to_owned()),
        entrypoint: Some("cli".to_owned()),
        ..FirstSight::default()
    }
}

fn capture(fx: &Fixture, session: Uuid, first: FirstSight) -> Sighting {
    sighting(fx, session, SightedVia::Capture).with_first_sight(first)
}

#[tokio::test]
async fn first_sight_written_in_admit_transaction() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let kept = Uuid::new_v4();
    let rolled = Uuid::new_v4();
    let mut tx = fx.handle.pool().begin().await?;
    assert!(
        admit(&mut tx, &capture(&fx, kept, cli("2.1.337")))
            .await?
            .created
    );
    tx.commit().await?;
    let mut tx = fx.handle.pool().begin().await?;
    let admitted = admit(&mut tx, &capture(&fx, rolled, cli("2.1.337"))).await?;
    assert!(admitted.created);
    tx.rollback().await?;

    let Some(found) = facts(&fx, kept).await? else {
        anyhow::bail!("the committed session row is missing");
    };
    assert_eq!(found.kind.as_deref(), Some("interactive"));
    assert_eq!(found.kind_rule.as_deref(), Some("entrypoint_cli"));
    assert_eq!(found.client_version.as_deref(), Some("2.1.337"));
    assert_eq!(first_contexts(&fx, kept).await?, 1);
    assert_eq!(facts(&fx, rolled).await?, None);
    assert_eq!(first_contexts(&fx, rolled).await?, 0);
    fx.db.cleanup().await
}

#[tokio::test]
async fn concurrent_first_sightings_make_one_first_context() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let session = Uuid::new_v4();
    let sight = || {
        let pool = fx.handle.pool().clone();
        let sighting = capture(&fx, session, cli("2.1.1"));
        async move {
            let mut tx = pool.begin().await?;
            let admitted = admit(&mut tx, &sighting).await?;
            tx.commit().await?;
            anyhow::Ok(admitted.created)
        }
    };
    let (a, b) = tokio::join!(sight(), sight());
    assert_eq!(u8::from(a?) + u8::from(b?), 1);
    assert_eq!(first_contexts(&fx, session).await?, 1);
    fx.db.cleanup().await
}

#[tokio::test]
async fn notebook_first_then_sdk_capture_enriches_kind_and_client() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let session = Uuid::new_v4();
    let mut conn = fx.handle.pool().acquire().await?;
    assert!(
        admit(&mut conn, &sighting(&fx, session, SightedVia::Notebook))
            .await?
            .created
    );
    let notebook = facts(&fx, session).await?;
    assert_eq!(
        notebook
            .as_ref()
            .map(|f| (f.kind.as_deref(), f.kind_rule.as_deref())),
        Some((Some("unknown"), Some("none")))
    );

    let body = br#"{"messages":[],"system":[{"type":"text","text":"x-anthropic-billing-header: cc_version=2.1.340; cc_entrypoint=sdk-cli;"}]}"#;
    let sdk = FirstSight {
        request_body: Some(bytes::Bytes::from_static(body)),
        ..FirstSight::default()
    };
    let admitted = admit(&mut conn, &capture(&fx, session, sdk)).await?;
    assert!(!admitted.created);

    let Some(found) = facts(&fx, session).await? else {
        anyhow::bail!("the session row is missing");
    };
    assert_eq!(found.kind.as_deref(), Some("print"));
    assert_eq!(found.kind_rule.as_deref(), Some("entrypoint_sdk"));
    assert_eq!(found.client.as_deref(), Some("claude_code"));
    assert_eq!(found.client_version.as_deref(), Some("2.1.340"));
    assert_eq!(first_contexts(&fx, session).await?, 1);
    fx.db.cleanup().await
}

#[tokio::test]
async fn plain_launch_registered_first_then_sdk_capture_is_print() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let session = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO launch.launches (session_uuid, backend, folder) VALUES ($1, 'herdr', '/srv/fs')",
    )
    .bind(session)
    .execute(fx.handle.pool())
    .await?;
    let mut conn = fx.handle.pool().acquire().await?;
    let hook = sighting(&fx, session, SightedVia::Registration(RegisteredVia::Hook));
    assert!(admit(&mut conn, &hook).await?.created);
    let registered = facts(&fx, session).await?;
    assert_eq!(
        registered
            .as_ref()
            .map(|f| (f.kind.as_deref(), f.kind_rule.as_deref())),
        Some((Some("interactive"), Some("launch_plain")))
    );

    let sdk = FirstSight {
        entrypoint: Some("sdk-cli".to_owned()),
        ..cli("2.1.2")
    };
    assert!(!admit(&mut conn, &capture(&fx, session, sdk)).await?.created);
    let found = facts(&fx, session).await?;
    assert_eq!(
        found
            .as_ref()
            .map(|f| (f.kind.as_deref(), f.kind_rule.as_deref())),
        Some((Some("print"), Some("entrypoint_sdk")))
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn later_sighting_fills_null_facts_only() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let session = Uuid::new_v4();
    let mut conn = fx.handle.pool().acquire().await?;
    assert!(
        admit(&mut conn, &capture(&fx, session, cli("2.1.1")))
            .await?
            .created
    );
    let later = FirstSight {
        permission_mode: Some("acceptEdits".to_owned()),
        ..cli("2.1.9")
    };
    let admitted = admit(&mut conn, &capture(&fx, session, later)).await?;
    assert!(!admitted.created);

    let Some(found) = facts(&fx, session).await? else {
        anyhow::bail!("the session row is missing");
    };
    assert_eq!(found.client_version.as_deref(), Some("2.1.1"));
    assert_eq!(found.permission_mode.as_deref(), Some("acceptEdits"));
    assert_eq!(found.kind_rule.as_deref(), Some("entrypoint_cli"));
    assert_eq!(first_contexts(&fx, session).await?, 1);
    fx.db.cleanup().await
}

#[tokio::test]
async fn admit_complete_row_writes_no_facts() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let session = Uuid::new_v4();
    let full = FirstSight {
        permission_mode: Some("default".to_owned()),
        ..cli("2.1.1")
    };
    let mut conn = fx.handle.pool().acquire().await?;
    assert!(
        admit(&mut conn, &capture(&fx, session, full.clone()))
            .await?
            .created
    );
    let before = xmin(&fx, session).await?;
    let admitted = admit(&mut conn, &capture(&fx, session, full)).await?;
    assert!(!admitted.created);
    assert_eq!(xmin(&fx, session).await?, before);
    assert_eq!(first_contexts(&fx, session).await?, 1);
    fx.db.cleanup().await
}
