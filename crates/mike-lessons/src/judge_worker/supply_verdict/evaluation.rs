use chrono::{DateTime, Duration, Utc};
use sha2::{Digest, Sha256};

use super::prompt::{user_message, valid};
use super::{JudgeError, Judgment, SupplyJudge};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::{JudgmentInput, NewVerdict, PendingVerdict};
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Live,
    History,
}

impl Purpose {
    pub fn actor(self) -> &'static str {
        match self {
            Self::Live => "supply_verdict",
            Self::History => "supply_verdict_history",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::History => "history",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Write {
    New,
    Replace,
}

pub(super) enum Judged {
    Stored,
    Failed,
    Unsure,
    Skipped,
    RateLimited(String),
}

pub(super) fn fingerprint(input: &str) -> String {
    hex::encode(Sha256::digest(input.as_bytes()))
}

fn evidence_seen(item: &PendingVerdict, user: &str) -> String {
    let shown = format!("{user}\n{}", super::jev::state(item));
    match &item.receipt {
        Some(receipt) => format!("{shown}\n{}", receipt.evidence),
        None => shown,
    }
}

fn storage_failed(step: &str, error: &PersistError) -> String {
    tracing::warn!(%error, step, "supply_verdict: a verdict could not be stored");
    format!("{step}: {error}")
}

pub(super) async fn judge_one(
    persist: &PersistHandle,
    judge: &impl SupplyJudge,
    item: &PendingVerdict,
    write: Write,
    now: DateTime<Utc>,
) -> Result<Judged, String> {
    let user = user_message(item);
    let purpose = if write == Write::New {
        Purpose::Live
    } else {
        Purpose::History
    };
    let input = JudgmentInput {
        fingerprint: fingerprint(&evidence_seen(item, &user)),
        rubric: judge.rubric(),
        purpose: purpose.name(),
    };
    let lessons = persist.lessons();
    let claim = lessons
        .claim_supply_judgment(item, input, now)
        .await
        .map_err(|error| storage_failed("claim", &error))?;
    let Some(claim) = claim else {
        return Ok(Judged::Skipped);
    };
    let mut memo = claim.memo.clone();
    let by_code = super::thread_call::judgment(item)
        .or_else(|| super::topic_use::judgment(item))
        .or_else(|| item.receipt.clone());
    let replayed = by_code.is_none() && claim.replay.is_some();
    let known = by_code.or_else(|| claim.replay.clone());
    let answer = match &known {
        Some(saved) => Ok(Judgment::Label(super::prompt::Answer {
            verdict: saved.verdict.clone(),
            rationale: saved.rationale.clone(),
            evidence: saved.evidence.clone(),
        })),
        None => judge.judge(item, &user, purpose).await,
    };
    if let Some(saved) = &known {
        judge.settled(item, saved).await;
    }
    if !replayed {
        memo.attempt = judge.attempt();
    }
    let (outcome, answer) = match answer {
        Ok(Judgment::Label(answer)) if valid(&answer) => {
            memo.settled("settled");
            (Judged::Stored, Some(answer))
        }
        Ok(Judgment::Unsure) => {
            memo.settled("unsure");
            (Judged::Unsure, None)
        }
        Err(JudgeError::RateLimited(error) | JudgeError::SessionAtCap(error)) => {
            memo.until = Some(now + Duration::hours(super::DEFER_HOURS));
            if memo.failures == 0 {
                memo.last_error = Some(error.clone());
            }
            memo.outcome = "rate_limited".to_owned();
            (Judged::RateLimited(error), None)
        }
        other => {
            let error = match other {
                Ok(Judgment::Label(answer)) => format!("unknown verdict: {}", answer.verdict),
                Err(error) => error.to_string(),
                Ok(Judgment::Unsure) => unreachable!(),
            };
            memo.failed(
                error,
                now,
                item.supplied_at + Duration::days(super::LOOKBACK_DAYS),
            );
            (Judged::Failed, None)
        }
    };
    let verdict = answer.as_ref().map(|answer| NewVerdict {
        item_id: item.item_id,
        verdict: &answer.verdict,
        rationale: &answer.rationale,
        evidence: &answer.evidence,
        model: known
            .as_ref()
            .map_or_else(|| judge.model(), |saved| saved.model.as_str()),
        input_text: &user,
        question_set: match &known {
            Some(saved) => saved.question_set.as_deref(),
            None => judge.question_set(item),
        },
    });
    let stored = lessons
        .finish_supply_judgment(&claim, &memo, verdict.as_ref())
        .await
        .map_err(|error| storage_failed("completion", &error))?;
    Ok(if stored { outcome } else { Judged::Skipped })
}
