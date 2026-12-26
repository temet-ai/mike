use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::change_record::ChangeKind;
use crate::store::persistence::PersistError;

#[derive(Default)]
struct NamedLate(AtomicU64);

#[derive(Debug, Clone)]
pub struct AuthorQuestion {
    pub change_event_id: i64,
    pub checkout: String,
    pub kind: String,
    pub path: Option<String>,
    pub before_sha: Option<String>,
    pub after_sha: Option<String>,
    pub branch: Option<String>,
    pub pushed: Option<String>,
    pub seat: Option<Uuid>,
    pub candidates: Option<serde_json::Value>,
    pub ref_home: Option<String>,
    pub folders: Option<serde_json::Value>,
    pub worktrees: Option<serde_json::Value>,
    pub owner: Option<i64>,
    pub edits_from: DateTime<Utc>,
    pub shells_from: DateTime<Utc>,
    pub changed_at: DateTime<Utc>,
}

pub struct NewAuthorQuestion<'a> {
    pub change_event_id: i64,
    pub kind: ChangeKind,
    pub detail: &'a serde_json::Value,
    pub machine: Uuid,
    pub edits_from: DateTime<Utc>,
    pub shells_from: DateTime<Utc>,
    pub changed_at: DateTime<Utc>,
    pub ref_home: Option<&'a str>,
    pub ask_after: DateTime<Utc>,
}

impl crate::store::persistence::fleet_repo::FleetDb<'_> {
    pub async fn mark_change_unanswered(
        self,
        asked: &NewAuthorQuestion<'_>,
    ) -> Result<(), PersistError> {
        crate::metrics::time_db("change_record_mark_unanswered", async move {
            sqlx::query_file!(
                "src/store/persistence/change_record/mark_change_unanswered.sql",
                asked.change_event_id,
                asked.kind.as_str(),
                asked.detail,
                asked.machine,
                asked.edits_from,
                asked.shells_from,
                asked.changed_at,
                asked.ref_home,
                asked.ask_after,
            )
            .execute(&self.pool)
            .await?;
            self.memo::<super::open_memo::OpenChangesMemo>().revise();
            Ok(())
        })
        .await
    }

    pub async fn changes_to_ask_about(
        self,
        machine: Uuid,
        now: DateTime<Utc>,
    ) -> Result<Vec<AuthorQuestion>, PersistError> {
        crate::metrics::time_db("change_record_to_ask_about", async move {
            let rows = sqlx::query_file_as!(
                AuthorQuestion,
                "src/store/persistence/change_record/changes_to_ask_about.sql",
                machine,
                now,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows)
        })
        .await
    }

    pub async fn unfinished_changes(
        self,
        checkout: &str,
        machine: Option<Uuid>,
        edit_window_ms: i64,
        now: DateTime<Utc>,
    ) -> Result<Vec<AuthorQuestion>, PersistError> {
        crate::metrics::time_db("change_record_unfinished", async move {
            let rows = sqlx::query_file_as!(
                AuthorQuestion,
                "src/store/persistence/change_record/unfinished_changes.sql",
                checkout,
                edit_window_ms,
                now,
                machine,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows)
        })
        .await
    }

    pub async fn end_naming(
        self,
        checkout: &str,
        machine: Option<Uuid>,
    ) -> Result<u64, PersistError> {
        crate::metrics::time_db("change_record_end_naming", async move {
            let done = sqlx::query_file!(
                "src/store/persistence/change_record/end_naming.sql",
                checkout,
                machine,
            )
            .execute(&self.pool)
            .await?;
            self.memo::<super::open_memo::OpenChangesMemo>().revise();
            Ok(done.rows_affected())
        })
        .await
    }

    pub async fn settle_change_author(
        self,
        event_id: i64,
        session: Option<i64>,
        kind: ChangeKind,
        detail: &serde_json::Value,
        now: DateTime<Utc>,
    ) -> Result<(), PersistError> {
        crate::metrics::time_db("change_record_settle_author", async move {
            let done = sqlx::query_file!(
                "src/store/persistence/change_record/settle_change_author.sql",
                event_id,
                session,
                kind.as_str(),
                detail,
                now,
            )
            .execute(&self.pool)
            .await?;
            self.memo::<super::open_memo::OpenChangesMemo>().revise();
            if session.is_some() && done.rows_affected() > 0 {
                self.memo::<NamedLate>().0.fetch_add(1, Ordering::AcqRel);
            }
            Ok(())
        })
        .await
    }

    pub fn authors_named_late(self) -> u64 {
        self.memo::<NamedLate>().0.load(Ordering::Acquire)
    }

    pub async fn ask_author_later(
        self,
        event_ids: &[i64],
        unusable_answer: bool,
        now: DateTime<Utc>,
    ) -> Result<(), PersistError> {
        if event_ids.is_empty() {
            return Ok(());
        }
        crate::metrics::time_db("change_record_ask_author_later", async move {
            sqlx::query_file!(
                "src/store/persistence/change_record/ask_author_later.sql",
                event_ids,
                unusable_answer,
                now,
            )
            .execute(&self.pool)
            .await?;
            Ok(())
        })
        .await
    }

    pub async fn forget_author_questions(
        self,
        machine: Uuid,
        now: DateTime<Utc>,
    ) -> Result<u64, PersistError> {
        crate::metrics::time_db("change_record_forget_author_questions", async move {
            let done = sqlx::query_file!(
                "src/store/persistence/change_record/forget_author_questions.sql",
                machine,
                now,
            )
            .execute(&self.pool)
            .await?;
            Ok(done.rows_affected())
        })
        .await
    }
}
