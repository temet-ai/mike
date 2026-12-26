use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{PendingSessions, PendingVerdict};
use crate::judge_worker::v2_judge::asker_of;
use crate::store::persistence::PersistError;

struct PendingRow {
    id: i64,
    supplied_at: DateTime<Utc>,
    source_revision: String,
    item_kind: String,
    route: String,
    item_text: String,
    lesson_id: Option<i64>,
    thread_id: Option<i64>,
    session_id: i64,
    session_uuid: Uuid,
    turn_id: i64,
    prompt_kind: String,
    user_prompt: Option<String>,
    final_reply: Option<String>,
    tools_used: Option<Vec<String>>,
    files_touched: Option<Vec<String>>,
    next_request_id: Option<i64>,
    next_message: Option<String>,
    span_turn_ids: Vec<i64>,
    chance: Option<f64>,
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
            sessions.judgment_rubric.as_deref(),
            sessions.now,
            &sessions.left_alone,
        )
        .fetch_all(self.pool())
        .await?;
        self.pending_of(rows).await
    }

    pub async fn supply_verdicts_to_rejudge(
        self,
        limit: i64,
        current_question_sets: &[String],
        rubric: &str,
        now: DateTime<Utc>,
    ) -> Result<Vec<PendingVerdict>, PersistError> {
        let rows = sqlx::query_file_as!(
            PendingRow,
            "src/store/persistence/supplied_items/rejudge_candidates.sql",
            limit,
            current_question_sets,
            rubric,
            now,
        )
        .fetch_all(self.pool())
        .await?;
        self.pending_of(rows).await
    }

    async fn pending_of(self, rows: Vec<PendingRow>) -> Result<Vec<PendingVerdict>, PersistError> {
        let supplied_turns: Vec<i64> = rows.iter().map(|r| r.turn_id).collect();
        let mut span_turns: Vec<i64> = rows
            .iter()
            .flat_map(|r| r.span_turn_ids.iter().copied())
            .collect();
        span_turns.sort_unstable();
        span_turns.dedup();
        let (topics, last_turns): (Vec<i64>, Vec<i64>) = rows
            .iter()
            .filter(|r| r.item_kind == "topic")
            .map(|r| {
                let last = r.span_turn_ids.iter().copied().max();
                (r.id, last.map_or(r.turn_id, |last| last.max(r.turn_id)))
            })
            .unzip();
        let mut recalls = self.topic_recalls(&topics, &last_turns).await?;
        let spans = self.supply_spans(&supplied_turns, &span_turns).await?;
        let items: Vec<i64> = rows.iter().map(|r| r.id).collect();
        let mut thread_calls = self.card_thread_calls(&items).await?;
        Ok(rows
            .into_iter()
            .map(|r| PendingVerdict {
                supplied_tool_calls: spans.calls_of(r.turn_id),
                span: spans.span(&r.span_turn_ids),
                thread_call: thread_calls.remove(&r.id),
                item_id: r.id,
                supplied_at: r.supplied_at,
                source_revision: r.source_revision,
                item_kind: r.item_kind,
                route: r.route,
                chance: r.chance,
                item_text: r.item_text,
                lesson_id: r.lesson_id,
                thread_id: r.thread_id,
                session_id: r.session_id,
                session_uuid: r.session_uuid,
                turn_id: r.turn_id,
                asker: asker_of(&r.prompt_kind),
                user_prompt: r.user_prompt,
                final_reply: r.final_reply,
                tools_used: r.tools_used.unwrap_or_default(),
                files_touched: r.files_touched.unwrap_or_default(),
                next_request_id: r.next_request_id,
                next_message: r.next_message,
                topic: recalls.remove(&r.id),
                receipt: None,
            })
            .collect())
    }
}
