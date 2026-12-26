use uuid::Uuid;

use super::tests::Fixture;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

#[tokio::test]
async fn record_standing_seen_keeps_the_union_and_ignores_a_subset() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let db = || f.handle.lessons();
    let (a, b) = (f.lessons[0], f.lessons[1]);
    let stored = || async {
        sqlx::query_as::<_, (i64, Vec<i64>)>(
            "SELECT seen.first_request_id, seen.lesson_ids
               FROM memory.standing_lessons_seen seen
               JOIN sessions.sessions s ON s.id = seen.session_id
              WHERE s.session_uuid = $1",
        )
        .bind(f.session)
        .fetch_one(f.handle.pool())
        .await
    };

    let first = db()
        .record_standing_seen(f.requests[0], f.session, &[a, a])
        .await?;
    let union = db()
        .record_standing_seen(f.requests[1], f.session, &[b, a])
        .await?;
    let after_union = stored().await?;
    let subset = db()
        .record_standing_seen(f.requests[2], f.session, &[b])
        .await?;
    let none = db()
        .record_standing_seen(f.requests[2], f.session, &[])
        .await?;

    assert_eq!((first, union, subset, none), (1, 1, 0, 0));
    let mut both = vec![a, b];
    both.sort_unstable();
    assert_eq!(after_union, (f.requests[0], both));
    assert_eq!(stored().await?, after_union, "a subset changes nothing");
    Ok(())
}

#[tokio::test]
async fn record_standing_seen_for_an_unknown_session_writes_nothing() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let written = f
        .handle
        .lessons()
        .record_standing_seen(f.requests[0], Uuid::new_v4(), &[f.lessons[0]])
        .await?;
    assert_eq!(written, 0);
    Ok(())
}
