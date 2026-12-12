use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{NewVerdict, PendingSessions, PendingVerdict};
use crate::store::persistence::PersistError;

struct PendingRow {
    id: i64,
    supplied_at: DateTime<Utc>,
    source_revision: String,
    item_kind: String,
    route: String,
    item_text: String,
    session_id: i64,
    session_uuid: Uuid,
    turn_id: i64,
    user_prompt: Option<String>,
    final_assistant_text: Option<String>,
    tools_used: Option<Vec<String>>,
    files_touched: Option<Vec<String>>,
    reaction: Option<String>,
    next_message: Option<String>,
    span_turn_ids: Vec<i64>,
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn supplied_items_pending_verdict(
        self,
        limit: i64,
        supplied_since: DateTime<Utc>,
        closed_before: DateTime<Utc>,
        sessions: &PendingSessions,
    ) -> Result<Vec<PendingVerdict>, PersistError> {
        let rows = sqlx::query_file_as!(
            PendingRow,
            "src/store/persistence/supplied_items/pending_verdicts.sql",
            limit,
            supplied_since,
            closed_before,
            &sessions.kinds,
            sessions.active_since,
            sessions.judgment_rubric.as_deref(),
            sessions.now,
        )
        .fetch_all(self.pool())
        .await?;
        self.pending_of(rows).await
    }

    pub async fn supply_verdicts_to_rejudge(
        self,
        limit: i64,
        question_set: &str,
        rubric: &str,
        now: DateTime<Utc>,
    ) -> Result<Vec<PendingVerdict>, PersistError> {
        let rows = sqlx::query_file_as!(
            PendingRow,
            "src/store/persistence/supplied_items/rejudge_candidates.sql",
            limit,
            question_set,
            rubric,
            now,
        )
        .fetch_all(self.pool())
        .await?;
        self.pending_of(rows).await
    }

    pub async fn replace_supply_verdict(
        self,
        verdict: &NewVerdict<'_>,
    ) -> Result<bool, PersistError> {
        let done = sqlx::query_file!(
            "src/store/persistence/supplied_items/replace_verdict.sql",
            verdict.item_id,
            verdict.verdict,
            verdict.rationale,
            verdict.evidence,
            verdict.model,
            verdict.input_text,
            verdict.question_set
        )
        .execute(self.pool())
        .await?;
        Ok(done.rows_affected() == 1)
    }

    async fn pending_of(self, rows: Vec<PendingRow>) -> Result<Vec<PendingVerdict>, PersistError> {
        let supplied_turns: Vec<i64> = rows.iter().map(|r| r.turn_id).collect();
        let mut span_turns: Vec<i64> = rows
            .iter()
            .flat_map(|r| r.span_turn_ids.iter().copied())
            .collect();
        span_turns.sort_unstable();
        span_turns.dedup();
        let spans = self.supply_spans(&supplied_turns, &span_turns).await?;
        Ok(rows
            .into_iter()
            .map(|r| PendingVerdict {
                supplied_tool_calls: spans.calls_of(r.turn_id),
                span: spans.span(&r.span_turn_ids),
                item_id: r.id,
                supplied_at: r.supplied_at,
                source_revision: r.source_revision,
                item_kind: r.item_kind,
                route: r.route,
                item_text: r.item_text,
                session_id: r.session_id,
                session_uuid: r.session_uuid,
                turn_id: r.turn_id,
                user_prompt: r.user_prompt,
                final_assistant_text: r.final_assistant_text,
                tools_used: r.tools_used.unwrap_or_default(),
                files_touched: r.files_touched.unwrap_or_default(),
                reaction: r.reaction,
                next_message: r.next_message,
            })
            .collect())
    }
}
