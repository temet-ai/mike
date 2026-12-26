use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use crate::lesson_cache::Choice;
use crate::store::persistence::PersistError;
use crate::wire::genuine::PromptAuthor;

mod as_sent;
mod card_thread_calls;
pub use as_sent::{AsSent, SuppliedLesson};
pub use card_thread_calls::ThreadCall;
mod confirmed;
pub use confirmed::Inserted;
mod copied_from;
pub use copied_from::CopiedFrom;
mod pending;
mod progress;
pub(crate) use progress::JudgmentInput;
#[cfg(test)]
pub(crate) use progress::JudgmentMemo;
pub use progress::SavedJudgment;
mod receipts;
pub use receipts::{DrawFigure, ItemReceipt, ReceiptFigure};
mod span;
mod topic_recall;
pub use span::{SpanTurn, TOOL_LINE_BYTES, cut_bytes, tool_line};
pub use topic_recall::TopicRecall;

#[cfg(test)]
mod compaction_tests;
#[cfg(test)]
mod context_tests;
#[cfg(test)]
mod copied_history_tests;
#[cfg(test)]
mod copied_supplies_migration_tests;
#[cfg(test)]
mod quoted_supplies_tests;
#[cfg(test)]
mod repeat_tests;
#[cfg(test)]
mod span_tests;
#[cfg(test)]
mod standing_seen_tests;
#[cfg(test)]
pub mod tests;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuppliedTopic {
    pub topic: String,
    pub route: &'static str,
    pub text: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Placement {
    pub starts_context: bool,
    pub continues: bool,
}

impl Placement {
    pub fn fresh(self) -> bool {
        self.starts_context || self.continues
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarriedCard {
    pub hash: String,
    pub copies: i32,
    pub added_by_proxy: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SuppliedItemRow {
    pub id: i64,
    pub request_id: i64,
    pub session_id: Uuid,
    pub item_kind: String,
    pub lesson_id: Option<i64>,
    pub thread_id: Option<i64>,
    pub thread_slug: Option<String>,
    pub card_hash: Option<String>,
    pub route: String,
    pub score: Option<f64>,
    pub chance: Option<f64>,
    pub item_text: String,
    pub supplied_at: DateTime<Utc>,
    pub verdict: Option<String>,
    pub rationale: Option<String>,
    pub evidence: Option<String>,
    pub judged_at: Option<DateTime<Utc>>,
    pub hand_verdict: Option<String>,
    pub judge_failures: i64,
    pub last_judge_error: Option<String>,
    pub judge_retry_after: Option<DateTime<Utc>>,
    pub judge_outcome: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PendingVerdict {
    pub item_id: i64,
    pub supplied_at: DateTime<Utc>,
    pub source_revision: String,
    pub item_kind: String,
    pub route: String,
    pub chance: Option<f64>,
    pub item_text: String,
    pub lesson_id: Option<i64>,
    pub thread_id: Option<i64>,
    pub session_id: i64,
    pub session_uuid: Uuid,
    pub turn_id: i64,
    pub asker: PromptAuthor,
    pub user_prompt: Option<String>,
    pub final_reply: Option<String>,
    pub tools_used: Vec<String>,
    pub files_touched: Vec<String>,
    pub next_request_id: Option<i64>,
    pub next_message: Option<String>,
    pub topic: Option<TopicRecall>,
    pub supplied_tool_calls: Vec<String>,
    pub span: Vec<SpanTurn>,
    pub thread_call: Option<ThreadCall>,
    pub receipt: Option<SavedJudgment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingSessions {
    pub kinds: Vec<String>,
    pub judgment_rubric: Option<String>,
    pub now: DateTime<Utc>,
    pub left_alone: Vec<i64>,
}

impl PendingSessions {
    pub fn for_judgment(mut self, rubric: String, now: DateTime<Utc>) -> Self {
        self.judgment_rubric = Some(rubric);
        self.now = now;
        self
    }

    pub fn of(kinds: &[crate::session_state::SessionKind]) -> Self {
        Self {
            kinds: kinds.iter().map(|kind| kind.as_str().to_owned()).collect(),
            judgment_rubric: None,
            now: Utc::now(),
            left_alone: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewVerdict<'a> {
    pub item_id: i64,
    pub verdict: &'a str,
    pub rationale: &'a str,
    pub evidence: &'a str,
    pub model: &'a str,
    pub input_text: &'a str,
    pub question_set: Option<&'a str>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SupplyFigure {
    pub item_kind: String,
    pub route: String,
    pub supplied: i64,
    pub bytes: i64,
    pub judged: i64,
    pub used: i64,
    pub corrected_anyway: i64,
    pub ignored: i64,
    pub bytes_ignored: i64,
    pub failing: i64,
    pub unresolved: i64,
    pub historical_pending: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SupplyHistoryProgress {
    pub pending: i64,
    pub unresolved: i64,
    pub failing: i64,
    pub settled: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct HandCheckRow {
    pub supplied_item_id: i64,
    pub request_id: i64,
    pub item_kind: String,
    pub route: String,
    pub item_text: String,
    pub verdict: String,
    pub rationale: String,
    pub evidence: String,
    pub input_text: String,
    pub judged_at: DateTime<Utc>,
    pub hand_verdict: Option<String>,
    pub hand_checked_by: Option<String>,
    pub hand_checked_at: Option<DateTime<Utc>>,
}

const RECORD_LESSONS: &str = include_str!("record_lessons.sql");
const RECORD_STANDING: &str = include_str!("record_standing.sql");
const RECORD_STANDING_SEEN: &str = include_str!("record_standing_seen.sql");
const STANDING_MAX_DISTANCE: f64 = 0.55;
const STANDING_PER_TURN: i64 = 2;

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn record_standing_lessons(
        self,
        closed_from: DateTime<Utc>,
        closed_before: DateTime<Utc>,
    ) -> Result<u64, PersistError> {
        crate::metrics::time_db("record_standing_lessons", async move {
            let done = sqlx::query(RECORD_STANDING)
                .bind(closed_from)
                .bind(closed_before)
                .bind(STANDING_MAX_DISTANCE)
                .bind(STANDING_PER_TURN)
                .execute(self.pool())
                .await?;
            Ok(done.rows_affected())
        })
        .await
    }

    pub async fn record_standing_seen(
        self,
        request_id: i64,
        session: Uuid,
        lesson_ids: &[i64],
    ) -> Result<u64, PersistError> {
        if lesson_ids.is_empty() {
            return Ok(0);
        }
        crate::metrics::time_db("record_standing_seen", async move {
            let done = sqlx::query(RECORD_STANDING_SEEN)
                .bind(request_id)
                .bind(session)
                .bind(lesson_ids)
                .execute(self.pool())
                .await?;
            Ok(done.rows_affected())
        })
        .await
    }

    pub async fn insert_supplied_lessons(
        self,
        request_id: i64,
        session: Uuid,
        lessons: &[SuppliedLesson],
        placement: Placement,
    ) -> Result<Inserted, PersistError> {
        if lessons.is_empty() {
            return Ok(Inserted::default());
        }
        let ids: Vec<i64> = lessons.iter().map(|l| l.lesson_id).collect();
        let routes: Vec<String> = lessons.iter().map(|l| l.route.to_owned()).collect();
        let scores: Vec<Option<f64>> = lessons.iter().map(|l| l.score).collect();
        let rules: Vec<Option<String>> = lessons
            .iter()
            .map(|l| l.choice.map(|choice| choice.rule.code().to_owned()))
            .collect();
        let situations: Vec<Option<f64>> = lessons
            .iter()
            .map(|l| l.choice.and_then(|choice| choice.situation).map(f64::from))
            .collect();
        let choices: Vec<Option<Choice>> = lessons.iter().map(|l| l.choice).collect();
        let probabilities: Vec<Option<f64>> = choices
            .iter()
            .map(|choice| choice.as_ref()?.selection?.useful)
            .collect();
        let fans: Vec<Option<i32>> = choices
            .iter()
            .map(|choice| choice.as_ref()?.fan)
            .map(|fan| fan.map(|fan| i32::try_from(fan).unwrap_or(i32::MAX)))
            .collect();
        let calibrations: Vec<Option<i64>> = vec![None; lessons.len()];
        let by_words: Vec<Option<bool>> = choices
            .iter()
            .map(|choice| choice.as_ref()?.by_words)
            .collect();
        let supplies: Vec<Option<i32>> = lessons.iter().map(|l| l.supplies).collect();
        let attempts: Vec<Option<Uuid>> = lessons
            .iter()
            .map(|l| l.sent_by.assignment().map(|assignment| assignment.attempt))
            .collect();
        let chances: Vec<Option<f64>> = lessons.iter().map(|l| l.sent_by.chance()).collect();
        let said = as_sent::rows(lessons);
        crate::metrics::time_db("record_supplied_lessons", async move {
            let rows: Vec<(String, i32)> = sqlx::query_as(RECORD_LESSONS)
                .bind(request_id)
                .bind(ids)
                .bind(routes)
                .bind(scores)
                .bind(session)
                .bind(placement.fresh())
                .bind(rules)
                .bind(situations)
                .bind(probabilities)
                .bind(fans)
                .bind(calibrations)
                .bind(by_words)
                .bind(supplies)
                .bind(attempts)
                .bind(chances)
                .bind(said)
                .fetch_all(self.pool())
                .await?;
            Ok(Inserted::of(&rows))
        })
        .await
    }

    pub async fn record_supplied_topics(
        self,
        request_id: i64,
        session: Uuid,
        topics: &[SuppliedTopic],
        placement: Placement,
    ) -> Result<u64, PersistError> {
        if topics.is_empty() {
            return Ok(0);
        }
        let names: Vec<String> = topics.iter().map(|t| t.topic.clone()).collect();
        let routes: Vec<String> = topics.iter().map(|t| t.route.to_owned()).collect();
        let texts: Vec<String> = topics.iter().map(|t| t.text.clone()).collect();
        crate::metrics::time_db("record_supplied_topics", async move {
            let done = sqlx::query_file!(
                "src/store/persistence/supplied_items/record_topics.sql",
                request_id,
                &names,
                &routes,
                &texts,
                session,
                placement.fresh(),
            )
            .execute(self.pool())
            .await?;
            Ok(done.rows_affected())
        })
        .await
    }

    pub async fn record_supplied_cards(
        self,
        request_id: i64,
        session: Uuid,
        cards: &[CarriedCard],
        placement: Placement,
    ) -> Result<u64, PersistError> {
        if cards.is_empty() {
            return Ok(0);
        }
        let hashes: Vec<String> = cards.iter().map(|c| c.hash.clone()).collect();
        let proxy: Vec<bool> = cards.iter().map(|c| c.added_by_proxy).collect();
        let copies: Vec<i32> = cards.iter().map(|c| c.copies).collect();
        crate::metrics::time_db("record_supplied_cards", async move {
            let done = sqlx::query_file!(
                "src/store/persistence/supplied_items/record_cards.sql",
                request_id,
                &hashes,
                &proxy,
                session,
                &copies,
                placement.continues,
            )
            .execute(self.pool())
            .await?;
            Ok(done.rows_affected())
        })
        .await
    }

    pub async fn supplied_items_for_request(
        self,
        request_id: i64,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<SuppliedItemRow>, PersistError> {
        let rows = sqlx::query_file_as!(
            SuppliedItemRow,
            "src/store/persistence/supplied_items/list_by_request.sql",
            request_id,
            limit,
            offset
        )
        .fetch_all(self.pool())
        .await?;
        Ok(rows)
    }

    pub async fn supplied_items_for_session(
        self,
        session: Uuid,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<SuppliedItemRow>, PersistError> {
        let rows = sqlx::query_file_as!(
            SuppliedItemRow,
            "src/store/persistence/supplied_items/list_by_session.sql",
            session,
            limit,
            offset
        )
        .fetch_all(self.pool())
        .await?;
        Ok(rows)
    }

    pub async fn supply_figures(
        self,
        since: DateTime<Utc>,
    ) -> Result<Vec<SupplyFigure>, PersistError> {
        let rows = sqlx::query_file_as!(
            SupplyFigure,
            "src/store/persistence/supplied_items/figures.sql",
            since,
            &crate::judge_worker::supply_verdict::jev::current_question_sets()[..]
        )
        .fetch_all(self.pool())
        .await?;
        Ok(rows)
    }

    pub async fn supply_history_progress(self) -> Result<SupplyHistoryProgress, PersistError> {
        Ok(sqlx::query_file_as!(
            SupplyHistoryProgress,
            "src/store/persistence/supplied_items/history_progress.sql",
            &crate::judge_worker::supply_verdict::jev::current_question_sets()[..],
        )
        .fetch_one(self.pool())
        .await?)
    }

    pub async fn supply_hand_sample(
        self,
        week_start: DateTime<Utc>,
        size: i64,
    ) -> Result<Vec<HandCheckRow>, PersistError> {
        let rows = sqlx::query_file_as!(
            HandCheckRow,
            "src/store/persistence/supplied_items/hand_sample.sql",
            week_start,
            size
        )
        .fetch_all(self.pool())
        .await?;
        Ok(rows)
    }

    pub async fn set_supply_hand_verdict(
        self,
        item_id: i64,
        verdict: &str,
        checked_by: &str,
    ) -> Result<bool, PersistError> {
        let row = sqlx::query_file!(
            "src/store/persistence/supplied_items/set_hand_verdict.sql",
            item_id,
            verdict,
            checked_by
        )
        .fetch_optional(self.pool())
        .await?;
        Ok(row.is_some())
    }
}
