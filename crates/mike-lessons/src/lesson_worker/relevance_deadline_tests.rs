use std::time::Duration;

use super::{EMBED_STEP_TIMEOUT, in_time};
use crate::analysis::embeddings::EmbedError;

async fn answered_after(delay: Duration) -> Option<&'static str> {
    in_time(EMBED_STEP_TIMEOUT, async {
        tokio::time::sleep(delay).await;
        Ok::<_, EmbedError>("vector")
    })
    .await
}

#[tokio::test(start_paused = true)]
async fn in_time_step_vector_before_and_after_300_ms_is_used_and_dropped() {
    let limit = Duration::from_millis(300);
    let moment = Duration::from_millis(1);
    assert_eq!(answered_after(limit - moment).await, Some("vector"));
    let started = tokio::time::Instant::now();
    assert_eq!(answered_after(limit + moment).await, None);
    assert_eq!(started.elapsed(), limit);
}
