use super::classify_memo::ClassifiedSessionsMemo;
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptToClassify {
    pub request_id: i64,
    pub session_id: i64,
    pub human_prompt: String,
    pub last_user_message: String,
    pub author: String,
    pub has_agent_id: bool,
    pub user_agent: Option<String>,
    pub origin_header: Option<String>,
    pub session_uuid: uuid::Uuid,
    pub filed_as_a_programs: bool,
    pub launcher: Option<String>,
    pub has_brief: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinalText {
    pub turn_id: i64,
    pub text: Option<String>,
}

impl crate::store::persistence::dossier_repo::DossierDb<'_> {
    pub async fn load_prompts_needing_classification(
        self,
        session_ids: &[i64],
        classifier_version: &str,
    ) -> Result<Vec<PromptToClassify>, PersistError> {
        if session_ids.is_empty() {
            return Ok(Vec::new());
        }
        let memo = self.memo::<ClassifiedSessionsMemo>();
        let persist: &PersistHandle = &self;
        let unchecked = memo
            .unchecked(persist, session_ids, classifier_version)
            .await?;
        if unchecked.session_ids.is_empty() {
            return Ok(Vec::new());
        }
        let pending = self
            .prompts_pending(&unchecked.session_ids, classifier_version)
            .await?;
        let pending_sessions: Vec<i64> = pending.iter().map(|p| p.session_id).collect();
        unchecked.remember_classified(&pending_sessions, classifier_version);
        Ok(pending)
    }

    async fn prompts_pending(
        self,
        session_ids: &[i64],
        classifier_version: &str,
    ) -> Result<Vec<PromptToClassify>, PersistError> {
        crate::metrics::time_db("load_prompts_needing_classification", async move {
            Ok(sqlx::query_file_as!(
                PromptToClassify,
                "src/store/persistence/turn_facts/prompts_pending.sql",
                session_ids,
                classifier_version,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn load_operator_prompts_typed_in_loops(
        self,
        session_ids: &[i64],
        classifier_version: &str,
    ) -> Result<Vec<PromptToClassify>, PersistError> {
        if session_ids.is_empty() {
            return Ok(Vec::new());
        }
        crate::metrics::time_db("load_operator_prompts_typed_in_loops", async move {
            Ok(sqlx::query_file_as!(
                PromptToClassify,
                "src/store/persistence/turn_facts/prompts_typed_in_loops.sql",
                session_ids,
                classifier_version,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn load_final_texts(self, turn_ids: &[i64]) -> Result<Vec<FinalText>, PersistError> {
        if turn_ids.is_empty() {
            return Ok(Vec::new());
        }
        crate::metrics::time_db("load_final_texts", async move {
            Ok(sqlx::query_as!(
                FinalText,
                r#"SELECT t.id AS turn_id, t.final_assistant_text AS text
                     FROM memory.operator_turns t
                    WHERE t.id = ANY($1)
                    ORDER BY t.id"#,
                turn_ids,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }
}
