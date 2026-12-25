use crate::store::persistence::PersistError;

impl crate::store::persistence::launch_repo::LaunchDb<'_> {
    pub async fn reply_answers_session(
        self,
        in_reply_to_id: i64,
        session_id: i64,
    ) -> Result<bool, PersistError> {
        crate::metrics::time_db("mailbox_reply_answers_session", async move {
            let found = sqlx::query_scalar!(
                r#"SELECT EXISTS (
                       SELECT 1 FROM mailbox.messages p
                        WHERE p.id = $1 AND p.from_session_id = $2
                   ) AS "found!""#,
                in_reply_to_id,
                session_id,
            )
            .fetch_one(&self.pool)
            .await?;
            Ok(found)
        })
        .await
    }

    pub async fn release_held_message(
        self,
        message_uuid: uuid::Uuid,
    ) -> Result<bool, PersistError> {
        crate::metrics::time_db("mailbox_release_held_message", async move {
            let done = sqlx::query!(
                "UPDATE mailbox.messages
                    SET held_until_turn = false
                  WHERE message_uuid = $1
                    AND held_until_turn",
                message_uuid,
            )
            .execute(&self.pool)
            .await?;
            Ok(done.rows_affected() > 0)
        })
        .await
    }
}
