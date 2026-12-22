use super::{
    PriorFireRow, SessionSteeringRow, SteeredRequestRow, SteeringVocabulary, VocabTermRow,
};
use crate::store::persistence::PersistError;

impl crate::store::persistence::steerer_repo::SteererDb<'_> {
    pub async fn fetch_steered_request(
        self,
        request_id: i64,
    ) -> Result<Option<SteeredRequestRow>, PersistError> {
        crate::metrics::time_db("fetch_steered_request", async move {
            let row = sqlx::query_as!(
                SteeredRequestRow,
                r#"SELECT
                       request_id,
                       response_id,
                       session_uuid,
                       operator_turn_id,
                       steerer_name,
                       steerer_display_name,
                       authority,
                       mode,
                       verdict,
                       off_thread_topic,
                       confidence,
                       payload_text,
                       anchor_text,
                       verdict_json,
                       model,
                       sent_at,
                       processed_at,
                       expires_at,
                       reverted_at,
                       revert_reason,
                       created_at,
                       trigger_request_id
                   FROM mike.steered_requests_v
                  WHERE request_id = $1"#,
                request_id,
            )
            .fetch_optional(&self.pool)
            .await?;
            Ok(row)
        })
        .await
    }

    pub async fn fetch_session_steering(
        self,
        session_uuid: uuid::Uuid,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<SessionSteeringRow>, PersistError> {
        let rows = sqlx::query_as!(
            SessionSteeringRow,
            r#"SELECT
                   intervention_id,
                   session_id,
                   session_uuid,
                   project_path,
                   steerer_name,
                   steerer_display_name,
                   verdict,
                   authority,
                   mode,
                   trigger_request_id,
                   sent_request_id,
                   sent_response_id,
                   operator_turn_id,
                   gate_reason,
                   off_thread_topic,
                   confidence,
                   anchor_text,
                   verdict_json,
                   payload_text,
                   model,
                   sent_at,
                   processed_at,
                   expires_at,
                   reverted_at,
                   revert_reason,
                   created_at
               FROM mike.session_steering_v
              WHERE session_uuid = $1
              ORDER BY created_at DESC
              OFFSET $2 LIMIT $3"#,
            session_uuid,
            offset,
            limit,
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    pub async fn count_session_steering(
        self,
        session_uuid: uuid::Uuid,
    ) -> Result<i64, PersistError> {
        let count = sqlx::query_scalar!(
            "SELECT COUNT(*) AS \"count!\"
               FROM mike.session_steering_v
              WHERE session_uuid = $1",
            session_uuid,
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(count)
    }

    pub async fn get_session_project_id(
        self,
        session_uuid: uuid::Uuid,
    ) -> Result<Option<i64>, PersistError> {
        crate::metrics::time_db("get_session_project_id", async move {
            Ok(sqlx::query_scalar!(
                "SELECT project_id FROM sessions.sessions WHERE session_uuid = $1",
                session_uuid,
            )
            .fetch_optional(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn fetch_prior_fires_for_session(
        self,
        session_db_id: i64,
        steerer_id: i64,
        limit: i64,
    ) -> Result<Vec<PriorFireRow>, PersistError> {
        crate::metrics::time_db("fetch_prior_fires_for_session", async move {
            let rows = sqlx::query_as!(
                PriorFireRow,
                r#"SELECT off_thread_topic, created_at
                     FROM steering.interventions
                    WHERE session_id = $1 AND steerer_id = $2
                    ORDER BY created_at DESC
                    LIMIT $3"#,
                session_db_id,
                steerer_id,
                limit,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows)
        })
        .await
    }

    pub async fn fetch_steering_vocabulary(self) -> Result<SteeringVocabulary, PersistError> {
        let rows = sqlx::query!(
            r#"SELECT 'authority' AS "kind!", code AS "code!", description AS "description!"
                 FROM steering.authorities
               UNION ALL
               SELECT 'mode', code, description FROM steering.modes
               UNION ALL
               SELECT 'verdict', code, description FROM steering.verdicts
               ORDER BY 1, 2"#,
        )
        .fetch_all(&self.pool)
        .await?;
        let mut vocabulary = SteeringVocabulary {
            authorities: Vec::new(),
            modes: Vec::new(),
            verdicts: Vec::new(),
        };
        for row in rows {
            let term = VocabTermRow {
                code: row.code,
                description: row.description,
            };
            match row.kind.as_str() {
                "authority" => vocabulary.authorities.push(term),
                "mode" => vocabulary.modes.push(term),
                _ => vocabulary.verdicts.push(term),
            }
        }
        Ok(vocabulary)
    }
}
