use mike::resync::ResyncEngine;
use mike::store::models::RequestStatus;
use mike::store::persistence::{HeldPolicy, PersistHandle};
use mike::store::tests::make_test_request;
use serde_json::Value;

use crate::test_db::TestDb;

pub(super) const FIRST: [&str; 2] = [
    r#"{"model":"m","max_tokens":16,"system":[{"type":"text","text":"You help."}],"messages":[{"role":"user","content":"hello"}],"metadata":{"user_id":"u"}}"#,
    r#"{"model":"m","max_tokens":16,"system":[{"type":"text","text":"You help."}],"messages":[{"role":"user","content":[{"type":"text","text":"hello"},{"type":"text","text":"a reminder"}]}],"metadata":{"user_id":"u"}}"#,
];
pub(super) const SECOND: [&str; 2] = [
    r#"{"model":"m","max_tokens":16,"system":[{"type":"text","text":"You help."}],"messages":[{"role":"user","content":"hello"},{"role":"assistant","content":"hi"},{"role":"user","content":[{"type":"text","text":"go on","cache_control":{"type":"ephemeral"}}]}],"metadata":{"user_id":"u"}}"#,
    r#"{"model":"m","max_tokens":32,"system":[{"type":"text","text":"You help."}],"messages":[{"role":"user","content":"hello"},{"role":"assistant","content":"hi"},{"role":"user","content":[{"type":"text","text":"go on","cache_control":{"type":"ephemeral"}},{"type":"text","text":"a note"}]}],"metadata":{"user_id":"u"}}"#,
];

pub(super) async fn capture(
    handle: &PersistHandle,
    session: &str,
    [original, sent]: [&'static str; 2],
) -> anyhow::Result<()> {
    let mut req = make_test_request(None, session);
    req.request_body = Some(bytes::Bytes::from_static(original.as_bytes()));
    req.sent_body = Some(bytes::Bytes::from_static(sent.as_bytes()));
    req.filter_applied = true;
    req.status = RequestStatus::Complete;
    req.response_status = Some(200);
    req.response_body = Some(bytes::Bytes::from_static(br#"{"content":[]}"#));
    req.completed_at = Some(chrono::Utc::now());
    handle.record_request(&req, HeldPolicy::WriteNow).await?;
    Ok(())
}

pub(super) async fn request_ids(handle: &PersistHandle) -> anyhow::Result<Vec<i64>> {
    Ok(
        sqlx::query_scalar("SELECT id FROM requests.requests ORDER BY id")
            .fetch_all(handle.pool())
            .await?,
    )
}

async fn bodies(handle: &PersistHandle) -> anyhow::Result<Vec<[Option<Value>; 2]>> {
    let mut found = Vec::new();
    for id in request_ids(handle).await? {
        let id = u64::try_from(id)?;
        let original = handle.fetch_request_body_by_id(id).await?.map(|b| b.bytes);
        let sent = handle.fetch_request_sent_body_by_id(id).await?;
        found.push([parsed(original)?, parsed(sent)?]);
    }
    Ok(found)
}

fn parsed(body: Option<bytes::Bytes>) -> anyhow::Result<Option<Value>> {
    Ok(body
        .map(|bytes| serde_json::from_slice(&bytes))
        .transpose()?)
}

#[tokio::test]
async fn replay_pending_captured_requests_keep_the_bodies_received_and_sent() -> anyhow::Result<()>
{
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let (source_db, dest_db) = (
        test_db.acquire_isolated().await?,
        test_db.acquire_isolated().await?,
    );
    let (source, dest) = (source_db.persist().await?, dest_db.persist().await?);
    let session = uuid::Uuid::new_v4().to_string();
    capture(&source, &session, FIRST).await?;
    capture(&source, &session, SECOND).await?;
    let captured = [
        [
            Some(serde_json::from_str(FIRST[0])?),
            Some(serde_json::from_str(FIRST[1])?),
        ],
        [
            Some(serde_json::from_str(SECOND[0])?),
            Some(serde_json::from_str(SECOND[1])?),
        ],
    ];
    assert_eq!(bodies(&source).await?, captured);

    let engine = ResyncEngine::new(source.pool().clone(), dest.pool().clone());
    engine.replay_pending().await?;

    assert!(!engine.has_pending().await?);
    assert_eq!(bodies(&dest).await?, captured);
    let again = engine.replay_pending().await?;
    assert_eq!(again.total_rows, 0, "{again:?}");
    source_db.cleanup().await?;
    dest_db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn replay_pending_request_that_points_at_a_later_one_is_carried() -> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let (source_db, dest_db) = (
        test_db.acquire_isolated().await?,
        test_db.acquire_isolated().await?,
    );
    let (source, dest) = (source_db.persist().await?, dest_db.persist().await?);
    let session = uuid::Uuid::new_v4().to_string();
    capture(&source, &session, FIRST).await?;
    capture(&source, &session, SECOND).await?;
    sqlx::query(
        "UPDATE requests.requests r SET correction_request_id = later.id
           FROM requests.requests later WHERE later.id > r.id",
    )
    .execute(source.pool())
    .await?;

    let engine = ResyncEngine::new(source.pool().clone(), dest.pool().clone());
    engine.replay_pending().await?;

    let carried: Vec<(Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT correction_request_id, predecessor_request_id FROM requests.requests ORDER BY id",
    )
    .fetch_all(dest.pool())
    .await?;
    let ids = request_ids(&dest).await?;
    assert_eq!(carried, [(Some(ids[1]), None), (None, Some(ids[0]))]);
    source_db.cleanup().await?;
    dest_db.cleanup().await?;
    Ok(())
}

async fn compositions(handle: &PersistHandle) -> anyhow::Result<Vec<(String, Option<String>)>> {
    Ok(
        sqlx::query_as("SELECT lane, agent_name FROM overrides.overrides ORDER BY id")
            .fetch_all(handle.pool())
            .await?,
    )
}

#[tokio::test]
async fn replay_pending_second_outage_is_carried_like_the_first() -> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let dest_db = test_db.acquire_isolated().await?;
    let dest = dest_db.persist().await?;
    let composed_before = compositions(&dest).await?;

    for turn in [FIRST, SECOND] {
        let source_db = test_db.acquire_isolated().await?;
        let source = source_db.persist().await?;
        capture(&source, &uuid::Uuid::new_v4().to_string(), turn).await?;
        sqlx::query(
            "INSERT INTO overrides.revisions (override_id, version, label, blocks, mode_id)
             SELECT id, 2, 'edited during the outage', blocks, mode_id FROM overrides.overrides",
        )
        .execute(source.pool())
        .await?;
        let engine = ResyncEngine::new(source.pool().clone(), dest.pool().clone());
        engine.replay_pending().await?;
        assert!(!engine.has_pending().await?);
        source_db.cleanup().await?;
    }

    assert_eq!(request_ids(&dest).await?.len(), 2);
    assert_eq!(compositions(&dest).await?, composed_before);
    let edits_of: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT o.agent_name FROM overrides.revisions v
           JOIN overrides.overrides o ON o.id = v.override_id
          WHERE v.label = 'edited during the outage'",
    )
    .fetch_all(dest.pool())
    .await?;
    assert_eq!(edits_of, vec![composed_before[0].1.clone(); 2]);
    dest_db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn replay_pending_requests_an_older_mike_drained_get_their_bodies() -> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let (source_db, dest_db) = (
        test_db.acquire_isolated().await?,
        test_db.acquire_isolated().await?,
    );
    let (source, dest) = (source_db.persist().await?, dest_db.persist().await?);
    let session = uuid::Uuid::new_v4().to_string();
    capture(&source, &session, FIRST).await?;
    capture(&source, &session, SECOND).await?;
    let engine = ResyncEngine::new(source.pool().clone(), dest.pool().clone());
    engine.replay_pending().await?;
    for as_the_older_mike_left_it in [
        "DELETE FROM requests.sent_messages",
        "UPDATE requests.messages SET cache_control = NULL",
        "UPDATE requests.requests SET request_envelope = NULL, sent_envelope = NULL,
                sent_message_count = NULL",
    ] {
        sqlx::query(as_the_older_mike_left_it)
            .execute(dest.pool())
            .await?;
    }
    sqlx::query("DELETE FROM sync.cursor WHERE table_name = 'requests.sent_messages'")
        .execute(source.pool())
        .await?;
    assert_ne!(bodies(&dest).await?, bodies(&source).await?);

    engine.replay_pending().await?;

    assert_eq!(bodies(&dest).await?, bodies(&source).await?);
    source_db.cleanup().await?;
    dest_db.cleanup().await?;
    Ok(())
}
