use crate::store::persistence::lessons_repo::LessonsPersist as _;
use chrono::{Duration, Utc};

use super::tests::{Fixture, any_session, lesson};

#[tokio::test]
async fn pending_verdicts_leave_out_a_launcher_turn() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    for (request, id) in f.requests[..2].iter().zip(&f.lessons) {
        f.handle
            .lessons()
            .record_supplied_lessons(
                *request,
                f.session,
                &[lesson(*id, "proxy", None)],
                Default::default(),
            )
            .await?;
    }
    sqlx::query("UPDATE memory.turn_facts SET prompt_kind = 'launcher' WHERE max_request_id = $1")
        .bind(f.requests[0])
        .execute(f.handle.pool())
        .await?;
    let now = Utc::now() + Duration::hours(1);
    let pending = f
        .handle
        .lessons()
        .supplied_items_pending_verdict(10, now - Duration::days(14), now, &any_session(now))
        .await?;
    assert_eq!(pending.len(), 1, "{pending:?}");
    assert!(pending[0].item_text.contains("shared tree"), "{pending:?}");
    Ok(())
}
