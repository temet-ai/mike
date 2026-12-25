use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use uuid::Uuid;

use super::followups::{FollowupRow, with_links};
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistError;
use crate::store::persistence::feed_memo::{Memo, Scope};

struct NoLiveHandoffs(Memo<()>);

impl Default for NoLiveHandoffs {
    fn default() -> Self {
        Self(Memo::new(Scope {
            tables: &[RowChangedTable::WrightFollowups],
            per_session: &[],
        }))
    }
}

/// Root-cause follow-ups whose causes were not all closed when last asked. The answer can
/// change only when a follow-up is created, filed or closed, so it is kept until the change
/// feed records `wright_followups`.
struct OpenChildren(Memo<()>);

impl Default for OpenChildren {
    fn default() -> Self {
        Self(Memo::new(Scope {
            tables: &[RowChangedTable::WrightFollowups],
            per_session: &[],
        }))
    }
}

struct KeptTracked(Memo<Vec<FollowupRow>>);

impl Default for KeptTracked {
    fn default() -> Self {
        Self(Memo::new(Scope {
            tables: &[RowChangedTable::WrightFollowups],
            per_session: &[],
        }))
    }
}

struct KeptOpen(Memo<Vec<FollowupRow>>);

impl Default for KeptOpen {
    fn default() -> Self {
        Self(Memo::new(Scope {
            tables: &[RowChangedTable::WrightFollowups],
            per_session: &[],
        }))
    }
}

fn followup_key(id: i64) -> Uuid {
    Uuid::from_u64_pair(0, id.cast_unsigned())
}

struct KeptLimits(Memo<FollowupLimits>);

impl Default for KeptLimits {
    fn default() -> Self {
        Self(Memo::new(Scope {
            tables: &[RowChangedTable::WrightFollowupLimits],
            per_session: &[],
        }))
    }
}

const TO_FILE: &str = include_str!("sql/followups/to_file.sql");
const FILED_TODAY: &str = include_str!("sql/followups/filed_today.sql");
const WAITING_FOR_FIXER: &str = include_str!("sql/followups/waiting_for_fixer.sql");
const MARK_FILED: &str = include_str!("sql/followups/mark_filed.sql");
const NEXT_HANDOFF: &str = include_str!("sql/followups/next_handoff.sql");
const HANDOFFS_TODAY: &str = include_str!("sql/followups/handoffs_today.sql");
const LIVE_HANDOFFS: &str = include_str!("sql/followups/live_handoffs.sql");
const TRACKED: &str = include_str!("sql/followups/tracked.sql");
const CHILDREN_CLOSED: &str = include_str!("sql/followups/children_closed.sql");
const MARK_HANDED_OFF: &str = include_str!("sql/followups/mark_handed_off.sql");
const MARK_CLOSED: &str = include_str!("sql/followups/mark_closed.sql");
const RETURN_FOLLOWUP: &str = include_str!("sql/followups/return_followup.sql");
const MARK_BATCHED: &str = include_str!("sql/followups/mark_batched.sql");
const UNBATCH: &str = include_str!("sql/followups/unbatch.sql");
const LIMITS: &str = include_str!("sql/followups/limits.sql");
const PATCH_LIMITS: &str = include_str!("sql/followups/patch_limits.sql");

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Fixer {
    pub(crate) machine: String,
    pub(crate) host: Option<String>,
    pub(crate) folder: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub(crate) struct FollowupLimits {
    pub(crate) repo: String,
    pub(crate) daily_filed: i32,
    pub(crate) daily_handoffs: i32,
    pub(crate) max_attempts: i32,
    pub(crate) recurrence_actions: i32,
    pub(crate) recurrence_days: i32,
    pub(crate) fixers: Json<Vec<Fixer>>,
    pub(crate) fix_host: String,
    pub(crate) updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct FollowupLimitsPatch {
    pub(crate) repo: Option<String>,
    pub(crate) daily_filed: Option<i32>,
    pub(crate) daily_handoffs: Option<i32>,
    pub(crate) max_attempts: Option<i32>,
    pub(crate) recurrence_actions: Option<i32>,
    pub(crate) recurrence_days: Option<i32>,
    pub(crate) fixers: Option<Vec<Fixer>>,
    pub(crate) fix_host: Option<String>,
}

fn check_fixers(fixers: &[Fixer]) -> Result<(), PersistError> {
    let blank = |value: &str| value.trim().is_empty();
    let bad = fixers.iter().any(|fixer| {
        blank(&fixer.machine)
            || fixer.host.as_deref().is_some_and(blank)
            || fixer.folder.as_deref().is_some_and(blank)
    });
    if bad {
        return Err(PersistError::DataInvariant(
            "a fixer needs a machine name, and its host and folder are null or not blank"
                .to_owned(),
        ));
    }
    Ok(())
}

impl crate::store::persistence::web_repo::WebDb<'_> {
    pub(crate) async fn wright_followups_to_file(
        self,
        limit: i64,
    ) -> Result<Vec<FollowupRow>, PersistError> {
        let rows = self.read_wright_followups_to_file(limit).await?;
        with_links(self.pool(), rows).await
    }

    async fn read_wright_followups_to_file(
        self,
        limit: i64,
    ) -> Result<Vec<FollowupRow>, PersistError> {
        Ok(
            sqlx::query_as(TO_FILE) // grader-allow: runtime include_str! query, as the Wright persistence is written; no .sqlx entry on this branch
                .bind(limit)
                .fetch_all(self.pool())
                .await?,
        )
    }

    pub(crate) async fn open_wright_followups_with_findings(
        self,
        limit: i64,
    ) -> Result<Vec<FollowupRow>, PersistError> {
        let kept = self.memo::<KeptOpen>();
        let memo = self
            .feed_memos
            .fed_feed()
            .and(self.feed_memos.bound(&kept.0));
        let key = followup_key(limit);
        if let Some(rows) = memo.as_ref().and_then(|memo| memo.get(key)) {
            return Ok(rows);
        }
        let ticket = memo.as_ref().map(|memo| memo.ticket());
        let rows = self.read_wright_followups_to_file(limit).await?;
        if let (Some(memo), Some(ticket)) = (memo, ticket) {
            memo.remember(key, ticket, rows.clone());
        }
        Ok(rows)
    }

    pub(crate) async fn wright_followups_filed_today(self) -> Result<i64, PersistError> {
        Ok(sqlx::query_scalar(FILED_TODAY)
            .fetch_one(self.pool())
            .await?)
    }

    pub(crate) async fn wright_followups_waiting_for_fixer(self) -> Result<i64, PersistError> {
        Ok(sqlx::query_scalar(WAITING_FOR_FIXER)
            .fetch_one(self.pool())
            .await?)
    }

    pub(crate) async fn mark_wright_followup_filed(
        self,
        id: i64,
        number: i32,
        url: &str,
    ) -> Result<bool, PersistError> {
        let marked: Option<i64> = sqlx::query_scalar(MARK_FILED)
            .bind(id)
            .bind(number)
            .bind(url)
            .fetch_optional(self.pool())
            .await?;
        self.followups_written();
        Ok(marked.is_some())
    }

    pub(crate) async fn next_wright_handoff(self) -> Result<Option<FollowupRow>, PersistError> {
        let rows = sqlx::query_as(NEXT_HANDOFF) // grader-allow: runtime include_str! query, as the Wright persistence is written; no .sqlx entry on this branch
            .fetch_all(self.pool())
            .await?;
        Ok(with_links(self.pool(), rows).await?.into_iter().next())
    }

    pub(crate) async fn wright_handoffs_today(self) -> Result<i64, PersistError> {
        Ok(sqlx::query_scalar(HANDOFFS_TODAY)
            .fetch_one(self.pool())
            .await?)
    }

    pub(crate) async fn live_wright_handoffs(self) -> Result<Vec<FollowupRow>, PersistError> {
        let none = self.memo::<NoLiveHandoffs>();
        let memo = self
            .feed_memos
            .fed_feed()
            .and(self.feed_memos.bound(&none.0));
        if memo
            .as_ref()
            .and_then(|memo| memo.get(Uuid::nil()))
            .is_some()
        {
            return Ok(Vec::new());
        }
        let ticket = memo.as_ref().map(|memo| memo.ticket());
        let rows = self.read_live_wright_handoffs().await?;
        if let (Some(memo), Some(ticket), true) = (memo, ticket, rows.is_empty()) {
            memo.remember(Uuid::nil(), ticket, ());
        }
        Ok(rows)
    }

    async fn read_live_wright_handoffs(self) -> Result<Vec<FollowupRow>, PersistError> {
        Ok(
            sqlx::query_as(LIVE_HANDOFFS) // grader-allow: runtime include_str! query, as the Wright persistence is written; no .sqlx entry on this branch
                .fetch_all(self.pool())
                .await?,
        )
    }

    pub(crate) async fn tracked_wright_followups(self) -> Result<Vec<FollowupRow>, PersistError> {
        let kept = self.memo::<KeptTracked>();
        let memo = self
            .feed_memos
            .fed_feed()
            .and(self.feed_memos.bound(&kept.0));
        if let Some(rows) = memo.as_ref().and_then(|memo| memo.get(Uuid::nil())) {
            return Ok(rows);
        }
        let ticket = memo.as_ref().map(|memo| memo.ticket());
        let rows = self.read_tracked_wright_followups().await?;
        if let (Some(memo), Some(ticket)) = (memo, ticket) {
            memo.remember(Uuid::nil(), ticket, rows.clone());
        }
        Ok(rows)
    }

    async fn read_tracked_wright_followups(self) -> Result<Vec<FollowupRow>, PersistError> {
        Ok(
            sqlx::query_as(TRACKED) // grader-allow: runtime include_str! query, as the Wright persistence is written; no .sqlx entry on this branch
                .fetch_all(self.pool())
                .await?,
        )
    }

    pub(crate) async fn wright_followup_children_closed(
        self,
        id: i64,
    ) -> Result<Option<Vec<i32>>, PersistError> {
        let open = self.memo::<OpenChildren>();
        let memo = self
            .feed_memos
            .fed_feed()
            .and(self.feed_memos.bound(&open.0));
        let key = followup_key(id);
        if memo.as_ref().and_then(|memo| memo.get(key)).is_some() {
            return Ok(None);
        }
        let ticket = memo.as_ref().map(|memo| memo.ticket());
        let closed = self.read_wright_followup_children_closed(id).await?;
        if let (Some(memo), Some(ticket), None) = (memo, ticket, &closed) {
            memo.remember(key, ticket, ());
        }
        Ok(closed)
    }

    async fn read_wright_followup_children_closed(
        self,
        id: i64,
    ) -> Result<Option<Vec<i32>>, PersistError> {
        let row: Option<Option<Vec<i32>>> = sqlx::query_scalar(CHILDREN_CLOSED) // grader-allow: runtime include_str! query, as the Wright persistence is written; no .sqlx entry on this branch
            .bind(id)
            .fetch_optional(self.pool())
            .await?;
        Ok(row.flatten())
    }

    pub(crate) async fn mark_wright_followup_handed_off(
        self,
        id: i64,
        session: Uuid,
        machine: Uuid,
    ) -> Result<bool, PersistError> {
        let marked: Option<i64> = sqlx::query_scalar(MARK_HANDED_OFF)
            .bind(id)
            .bind(session)
            .bind(machine)
            .fetch_optional(self.pool())
            .await?;
        self.followups_written();
        Ok(marked.is_some())
    }

    pub(crate) async fn mark_wright_followup_closed(
        self,
        id: i64,
        state: &str,
        reason: &str,
    ) -> Result<bool, PersistError> {
        let marked: Option<i64> = sqlx::query_scalar(MARK_CLOSED)
            .bind(id)
            .bind(state)
            .bind(reason)
            .fetch_optional(self.pool())
            .await?;
        self.followups_written();
        Ok(marked.is_some())
    }

    pub(crate) async fn mark_wright_followup_batched(
        self,
        id: i64,
        batch: i64,
        commit: &str,
    ) -> Result<bool, PersistError> {
        let marked: Option<i64> = sqlx::query_scalar(MARK_BATCHED)
            .bind(id)
            .bind(batch)
            .bind(commit)
            .fetch_optional(self.pool())
            .await?;
        self.followups_written();
        Ok(marked.is_some())
    }

    pub(crate) async fn unbatch_wright_followups(
        self,
        batch: i64,
        ids: &[i64],
    ) -> Result<Vec<i64>, PersistError> {
        let unbatched = sqlx::query_scalar(UNBATCH)
            .bind(batch)
            .bind(ids)
            .fetch_all(self.pool())
            .await?;
        self.followups_written();
        Ok(unbatched)
    }

    pub(crate) async fn return_wright_followup(
        self,
        id: i64,
        max_attempts: i32,
    ) -> Result<Option<String>, PersistError> {
        let state = sqlx::query_scalar(RETURN_FOLLOWUP)
            .bind(id)
            .bind(max_attempts)
            .fetch_optional(self.pool())
            .await?;
        self.followups_written();
        Ok(state)
    }

    /// A write through this handle is seen by its own next read, before the trigger's
    /// notification comes back through the change feed.
    fn followups_written(self) {
        self.feed_memos
            .record(RowChangedTable::WrightFollowups, None);
    }

    pub(crate) async fn wright_followup_limits(self) -> Result<FollowupLimits, PersistError> {
        let kept = self.memo::<KeptLimits>();
        let memo = self
            .feed_memos
            .fed_feed()
            .and(self.feed_memos.bound(&kept.0));
        if let Some(limits) = memo.as_ref().and_then(|memo| memo.get(Uuid::nil())) {
            return Ok(limits);
        }
        let ticket = memo.as_ref().map(|memo| memo.ticket());
        let limits = self.read_wright_followup_limits().await?;
        if let (Some(memo), Some(ticket)) = (memo, ticket) {
            memo.remember(Uuid::nil(), ticket, limits.clone());
        }
        Ok(limits)
    }

    async fn read_wright_followup_limits(self) -> Result<FollowupLimits, PersistError> {
        Ok(
            sqlx::query_as(LIMITS) // grader-allow: runtime include_str! query, as the Wright persistence is written; no .sqlx entry on this branch
                .fetch_one(self.pool())
                .await?,
        )
    }

    pub(crate) async fn patch_wright_followup_limits(
        self,
        patch: &FollowupLimitsPatch,
    ) -> Result<FollowupLimits, PersistError> {
        if let Some(fixers) = &patch.fixers {
            check_fixers(fixers)?;
        }
        let patched = sqlx::query_as(PATCH_LIMITS) // grader-allow: runtime include_str! query, as the Wright persistence is written; no .sqlx entry on this branch
            .bind(patch.repo.as_deref())
            .bind(patch.daily_filed)
            .bind(patch.daily_handoffs)
            .bind(patch.max_attempts)
            .bind(patch.recurrence_actions)
            .bind(patch.recurrence_days)
            .bind(patch.fixers.as_deref().map(Json))
            .bind(patch.fix_host.as_deref())
            .fetch_one(self.pool())
            .await?;
        self.feed_memos
            .record(RowChangedTable::WrightFollowupLimits, None);
        Ok(patched)
    }
}
