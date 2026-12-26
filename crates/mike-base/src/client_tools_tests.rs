use super::*;

fn session() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[tokio::test(start_paused = true)]
async fn wait_for_a_session_already_announced_answers_at_once() {
    let id = session();
    announce(&id, &[MAIL_TOOLS, THREAD_TOOLS]);
    let began = Instant::now();
    assert_eq!(
        wait_for(&id, Duration::from_secs(3)).await,
        vec![MAIL_TOOLS, THREAD_TOOLS]
    );
    assert_eq!(began.elapsed(), Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn wait_for_an_announcement_that_comes_later_answers_when_it_comes() {
    let id = session();
    let waiting = tokio::spawn({
        let id = id.clone();
        async move { wait_for(&id, Duration::from_secs(3)).await }
    });
    tokio::time::sleep(Duration::from_secs(1)).await;
    announce(&session(), &[THREAD_TOOLS]);
    announce(&id, &[MAIL_TOOLS]);
    assert_eq!(waiting.await.ok(), Some(vec![MAIL_TOOLS]));
}

#[tokio::test(start_paused = true)]
async fn wait_for_a_silent_session_gives_up_with_nothing() {
    let began = Instant::now();
    assert!(
        wait_for(&session(), Duration::from_secs(3))
            .await
            .is_empty()
    );
    assert_eq!(began.elapsed(), Duration::from_secs(3));
}

#[tokio::test(start_paused = true)]
async fn announced_an_old_announcement_does_not_count_for_a_new_start() {
    let id = session();
    announce(&id, &[THREAD_TOOLS]);
    tokio::time::sleep(COUNTS_FOR).await;
    assert!(announced(&id).is_empty());
    assert!(has(&id, THREAD_TOOLS));
}
