use crate::store::persistence::PersistHandle;

pub async fn may_be_sent(persist: &PersistHandle, session_id: i64) -> bool {
    let allowed = crate::metrics::time_db("eval_may_send_session", async {
        sqlx::query_scalar::<_, bool>("SELECT decisions.replay_may_read_session($1)")
            .bind(session_id)
            .fetch_one(persist.pool())
            .await
    })
    .await;
    allowed.unwrap_or_else(|error| {
        tracing::warn!(session_id, %error, "eval: whether a session is left out could not be read, so it is not sent");
        false
    })
}
