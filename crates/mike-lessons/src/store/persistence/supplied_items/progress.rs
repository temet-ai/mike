use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::{NewVerdict, PendingVerdict};
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct JudgmentMemo {
    pub until: Option<DateTime<Utc>>,
    pub failures: u32,
    pub last_error: Option<String>,
    pub fingerprint: String,
    pub rubric: String,
    pub source_revision: String,
    pub purpose: String,
    pub outcome: String,
    pub claim: Option<Uuid>,
    pub answer: Option<SavedJudgment>,
    pub attempt: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedJudgment {
    pub verdict: String,
    pub rationale: String,
    pub evidence: String,
    pub model: String,
    pub question_set: Option<String>,
}

impl From<&NewVerdict<'_>> for SavedJudgment {
    fn from(verdict: &NewVerdict<'_>) -> Self {
        Self {
            verdict: verdict.verdict.to_owned(),
            rationale: verdict.rationale.to_owned(),
            evidence: verdict.evidence.to_owned(),
            model: verdict.model.to_owned(),
            question_set: verdict.question_set.map(str::to_owned),
        }
    }
}

impl JudgmentMemo {
    fn from_value(value: Value) -> Result<Self, serde_json::Error> {
        if value.is_string() {
            return Ok(Self {
                until: Some(serde_json::from_value(value)?),
                ..Self::default()
            });
        }
        serde_json::from_value(value)
    }

    pub(crate) fn failed(&mut self, error: String, now: DateTime<Utc>, end: DateTime<Utc>) {
        self.failures = self.failures.saturating_add(1).min(8);
        let minutes = 30_i64.saturating_mul(1_i64 << self.failures.saturating_sub(1));
        self.until = Some(if self.failures >= 8 {
            end.max(now)
        } else {
            now + Duration::minutes(minutes.min(1440))
        });
        self.last_error = Some(error);
        self.outcome = "failed".to_owned();
    }

    pub(crate) fn settled(&mut self, outcome: &str) {
        self.until = None;
        self.failures = 0;
        self.last_error = None;
        self.outcome = outcome.to_owned();
    }
}

pub(crate) struct JudgmentInput {
    pub fingerprint: String,
    pub rubric: String,
    pub purpose: &'static str,
}

pub(crate) struct JudgmentClaim {
    pub session: Uuid,
    pub item: i64,
    pub token: Uuid,
    pub memo: JudgmentMemo,
    pub expires_at: Option<DateTime<Utc>>,
    pub replay: Option<SavedJudgment>,
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub(crate) async fn claim_supply_judgment(
        self,
        item: &PendingVerdict,
        input: JudgmentInput,
        now: DateTime<Utc>,
    ) -> Result<Option<JudgmentClaim>, PersistError> {
        let mut tx = self.pool().begin().await?;
        let subkey = item.item_id.to_string();
        let mut memo = lock_memo(&mut tx, item.session_uuid, &subkey).await?;
        if !source_matches(&mut tx, item.item_id, &item.source_revision).await? {
            tx.commit().await?;
            return Ok(None);
        }
        if memo.until.is_some_and(|until| until > now) || memo.failures >= 8 {
            tx.commit().await?;
            return Ok(None);
        }
        let expired_claim = memo.outcome == "claimed";
        if expired_claim {
            memo.failed(
                "previous call completion is unknown".to_owned(),
                now,
                item.supplied_at + Duration::days(14),
            );
            memo.claim = None;
        }
        let unchanged = memo.fingerprint == input.fingerprint && memo.rubric == input.rubric;
        let replay = if unchanged && memo.outcome == "superseded" {
            memo.answer.clone()
        } else {
            None
        };
        if !unchanged {
            memo.answer = None;
        }
        let waiting =
            expired_claim || (unchanged && matches!(memo.outcome.as_str(), "unsure" | "settled"));
        memo.source_revision = item.source_revision.clone();
        memo.fingerprint = input.fingerprint;
        memo.rubric = input.rubric;
        memo.purpose = input.purpose.to_owned();
        let token = Uuid::new_v4();
        if !waiting {
            memo.claim = Some(token);
            memo.until = Some(now + Duration::minutes(30));
            memo.outcome = "claimed".to_owned();
        }
        let expires_at = (input.purpose == "live").then_some(item.supplied_at + Duration::days(14));
        write_memo(&mut tx, item.session_uuid, &subkey, &memo, expires_at).await?;
        tx.commit().await?;
        Ok((!waiting).then_some(JudgmentClaim {
            session: item.session_uuid,
            item: item.item_id,
            token,
            memo,
            expires_at,
            replay,
        }))
    }

    pub(crate) async fn finish_supply_judgment(
        self,
        claim: &JudgmentClaim,
        completed: &JudgmentMemo,
        verdict: Option<&NewVerdict<'_>>,
    ) -> Result<bool, PersistError> {
        let mut tx = self.pool().begin().await?;
        let subkey = claim.item.to_string();
        let token = claim.token.to_string();
        let row = sqlx::query!(
            "SELECT value FROM state.session_memos WHERE session_uuid = $1
             AND kind = 'verdict_deferred' AND subkey = $2 AND value->>'claim' = $3 FOR UPDATE",
            claim.session,
            subkey,
            token,
        )
        .fetch_optional(&mut *tx)
        .await?;
        if row.is_none() {
            return Ok(false);
        }
        let valid = source_matches(&mut tx, claim.item, &claim.memo.source_revision).await?;
        let mut memo = completed.clone();
        memo.claim = None;
        if let Some(verdict) = verdict {
            memo.answer = Some(SavedJudgment::from(verdict));
        }
        if valid {
            if let Some(verdict) = verdict {
                write_verdict(&mut tx, verdict, completed.attempt).await?;
            }
        } else if verdict.is_some() {
            memo.outcome = "superseded".to_owned();
            memo.until = None;
        }
        write_memo(&mut tx, claim.session, &subkey, &memo, claim.expires_at).await?;
        tx.commit().await?;
        Ok(valid)
    }
}

async fn lock_memo(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session: Uuid,
    subkey: &str,
) -> Result<JudgmentMemo, PersistError> {
    sqlx::query!(
        "INSERT INTO state.session_memos (session_uuid, kind, subkey, value)
             VALUES ($1, 'verdict_deferred', $2, '{}'::jsonb) ON CONFLICT DO NOTHING",
        session,
        subkey,
    )
    .execute(&mut **tx)
    .await?;
    let row = sqlx::query!(
        "SELECT value FROM state.session_memos
             WHERE session_uuid = $1 AND kind = 'verdict_deferred' AND subkey = $2 FOR UPDATE",
        session,
        subkey,
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(JudgmentMemo::from_value(row.value)?)
}

async fn write_memo(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session: Uuid,
    subkey: &str,
    memo: &JudgmentMemo,
    expires_at: Option<DateTime<Utc>>,
) -> Result<(), PersistError> {
    let value = serde_json::to_value(memo)?;
    sqlx::query!(
        "UPDATE state.session_memos SET value = $3, expires_at = $4, updated_at = now()
             WHERE session_uuid = $1 AND kind = 'verdict_deferred' AND subkey = $2",
        session,
        subkey,
        value,
        expires_at,
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn source_matches(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    item: i64,
    revision: &str,
) -> Result<bool, PersistError> {
    lock_sources(tx, item).await?;
    let current = sqlx::query_file!(
        "src/store/persistence/supplied_items/current_revision.sql",
        item,
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(current.is_some_and(|row| row.source_revision == revision))
}

async fn lock_sources(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    item: i64,
) -> Result<(), PersistError> {
    let row = sqlx::query_file!(
        "src/store/persistence/supplied_items/lock_sources.sql",
        item
    )
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(row) = row {
        sqlx::query_file!(
            "src/store/persistence/supplied_items/lock_span_sources.sql",
            row.turn_id
        )
        .fetch_all(&mut **tx)
        .await?;
    }
    sqlx::query_file!(
        "src/store/persistence/supplied_items/lock_item_turn.sql",
        item
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(())
}

async fn write_verdict(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    verdict: &NewVerdict<'_>,
    attempt: Option<Uuid>,
) -> Result<(), PersistError> {
    sqlx::query(include_str!("commit_verdict.sql"))
        .bind(verdict.item_id)
        .bind(verdict.verdict)
        .bind(verdict.rationale)
        .bind(verdict.evidence)
        .bind(verdict.model)
        .bind(verdict.input_text)
        .bind(verdict.question_set)
        .bind(attempt)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
