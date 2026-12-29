use super::*;

#[tokio::test]
async fn a_refused_account_puts_back_one_input_and_pauses_no_other_machine() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (sid, _) = fx.session("interactive").await?;
    fx.enqueue(sid, 1).await?;
    let db = &fx.persist;
    let job = fx.take().await?;
    let waited = execution::scoped(db, &job, async {
        let error = LlmError::AccountRefused {
            status: 403,
            ran: false,
            message: "a payment is past due".to_owned(),
        };
        execution::refused(&error, Provider::Claude, LlmRole::SessionJudge).await;
        Completion::Empty
    })
    .await;
    assert!(matches!(waited, Completion::Wait("resource_refused", 60)));
    let refused_by: Option<String> =
        sqlx::query_scalar("SELECT refused_by FROM state.session_inputs WHERE id = $1")
            .bind(job.item)
            .fetch_one(db.pool())
            .await?;
    assert_eq!(refused_by.as_deref(), Some("claude: account_refused"));
    let pauses: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM state.session_resource_pause WHERE resource LIKE 'claude%'",
    )
    .fetch_one(db.pool())
    .await?;
    assert_eq!(pauses, 0);
    let elsewhere = execution::scoped(db, &job, async {
        let admitted = execution::check_resource(Provider::Claude, LlmRole::SessionJudge).await;
        assert!(admitted.is_ok(), "{admitted:?}");
        Completion::Empty
    })
    .await;
    assert!(matches!(elsewhere, Completion::Empty), "{elsewhere:?}");
    fx.db.cleanup().await
}
