use std::sync::Arc;

use arc_swap::ArcSwap;
use chrono::{TimeDelta, Utc};

use crate::lesson_worker::LessonSnapshot;
use crate::lesson_worker::refresh::refresh_lesson_cache_inner;
use crate::state_store::session::REPLAY_CAPACITY;
use crate::state_store::session_memos;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::Fixture;

#[tokio::test]
async fn boot_loaded_holdings_survive_first_refresh() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let session = f.session.to_string();
    let lesson = f.lessons[0];
    f.handle
        .lessons()
        .record_lesson_holdings(&session, "mod", &[(lesson, 1)], None)
        .await?;

    let cache = Arc::new(ArcSwap::from_pointee(LessonSnapshot::default()));
    session_memos().install_relevance(cache.load().relevance.clone());
    session_memos().install_source(Arc::new(f.handle.clone()));
    let boot = f
        .handle
        .load_boot_memos(
            Utc::now() - TimeDelta::hours(24),
            i64::try_from(REPLAY_CAPACITY)?,
        )
        .await?;
    assert!(boot.primed.contains(&session));
    session_memos().fill_boot(boot.rows, &boot.primed, boot.held);
    let before = cache.load_full();
    assert_eq!(
        before.relevance.holdings().holds_known(&session, lesson, 1),
        Some(true)
    );

    refresh_lesson_cache_inner(&f.handle, &cache).await;

    let after = cache.load_full();
    assert!(
        !Arc::ptr_eq(&before, &after),
        "the first refresh built a new snapshot"
    );
    assert!(after.lessons_fingerprint.is_some());
    assert_eq!(
        after.relevance.holdings().holds_known(&session, lesson, 1),
        Some(true)
    );
    Ok(())
}
