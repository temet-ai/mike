use std::time::Duration;

use super::{EMBED_STEP_TIMEOUT, STEP_FAILURES_BEFORE_PAUSE, embed_step_now, in_time};
use crate::analysis::embeddings::EmbedError;
use crate::analysis::{EmbeddingConfig, EmbeddingService};
use crate::lesson_cache::LessonRelevance;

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

#[tokio::test]
async fn embed_step_now_silent_service_costs_the_limit_three_times_and_then_nothing()
-> anyhow::Result<()> {
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let service = EmbeddingService::new(&EmbeddingConfig {
        enabled: true,
        url: format!("http://{}", silent.local_addr()?),
        model: "m".to_owned(),
        chunk_max_chars: 1500,
        allow_remote: false,
    });
    let relevance = LessonRelevance::default();
    tokio::time::pause();
    for call in 0..=STEP_FAILURES_BEFORE_PAUSE {
        let started = tokio::time::Instant::now();
        embed_step_now(&relevance, &service, ("the prompts", "Bash ls")).await;
        let waited = if call < STEP_FAILURES_BEFORE_PAUSE {
            EMBED_STEP_TIMEOUT
        } else {
            Duration::ZERO
        };
        let over = started.elapsed().checked_sub(waited);
        assert!(
            over.is_some_and(|over| over <= Duration::from_millis(1)),
            "call {call} took {:?}",
            started.elapsed()
        );
    }
    Ok(())
}
