pub mod composers;
pub mod facts;
pub mod rebuild;
pub mod unsettled;

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};

use crate::analysis::judge::evidence::{self, TurnEvidence, Wanted};
use crate::analysis::judge::input_v2::JudgeTurnContext;
pub use crate::analysis::judge::jev::POINT;
use crate::analysis::judge::jev::TurnFacts;
use crate::dossier::turn_receipts::EXTRACTOR;
use crate::judge_worker::jev_turn::facts_of;
use crate::judge_worker::v2_judge::context_from_row;
use crate::llm::decisions::learning::{NewExample, SyncScope, Synced};
use crate::llm::decisions::trace;
use crate::store::persistence::eval_repo::EvalPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};
use facts::Funnel;

const HISTORY: Duration = Duration::days(45);
const LOOKED_AT_AGAIN: Duration = Duration::days(3);
const TURNS_AT_ONCE: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    pub group_key: String,
    pub context: JudgeTurnContext,
    pub evidence: TurnEvidence,
}

impl Turn {
    pub fn item_key(&self) -> String {
        format!("turn:{}", self.context.turn_id)
    }

    pub fn facts(&self) -> TurnFacts<'_> {
        facts_of(&self.context, &self.evidence)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TurnExampleReport {
    pub funnel: Funnel,
    pub effects: u64,
    pub observed: i64,
    pub facts: Synced,
}

pub async fn sync(persist: &PersistHandle) -> Result<TurnExampleReport, PersistError> {
    sync_at(persist, Utc::now()).await
}

async fn settle_effects(persist: &PersistHandle, now: DateTime<Utc>) -> Result<u64, PersistError> {
    crate::metrics::time_db("turn_effects_settled", async move {
        let confirmed = sqlx::query(include_str!("confirm_effects.sql"))
            .bind(now - LOOKED_AT_AGAIN)
            .execute(persist.pool())
            .await?;
        let held = sqlx::query(include_str!("open_links_hold.sql"))
            .bind(now - HISTORY)
            .execute(persist.pool())
            .await?;
        Ok(confirmed.rows_affected() + held.rows_affected())
    })
    .await
}

pub async fn sync_at(
    persist: &PersistHandle,
    now: DateTime<Utc>,
) -> Result<TurnExampleReport, PersistError> {
    let mut report = TurnExampleReport {
        effects: settle_effects(persist, now).await?,
        ..TurnExampleReport::default()
    };
    let since = facts_since(persist, now).await?;
    let mut examples = Vec::new();
    let mut after = 0;
    loop {
        let batch = turns_after(persist, since, after).await?;
        let Some((last, _)) = batch.last() else {
            break;
        };
        after = *last;
        let mut observations = Vec::new();
        for turn in read(persist, batch).await? {
            let found = facts::found(&turn, &mut report.funnel);
            examples.extend(found.examples);
            observations.extend(found.observations);
        }
        report.observed += trace::observe(persist, &observations).await?;
    }
    report.facts = store(
        persist,
        POINT,
        (EXTRACTOR, facts::SOURCE_VERSION),
        since,
        &examples,
    )
    .await?;
    tracing::info!(
        turns = report.funnel.turns,
        settled = ?report.funnel.settled,
        unknown = %facts::unknown_json(&report.funnel),
        effects = report.effects,
        observed = report.observed,
        facts = ?report.facts,
        "turn evidence collected"
    );
    Ok(report)
}

async fn store(
    persist: &PersistHandle,
    point: &str,
    (source, source_version): (&str, i32),
    since: DateTime<Utc>,
    examples: &[NewExample],
) -> Result<Synced, PersistError> {
    let scope = SyncScope {
        point: point.to_owned(),
        source: source.to_owned(),
        source_version,
        since,
    };
    crate::llm::decisions::store(persist)
        .sync_learning_examples(&scope, examples)
        .await
}

async fn facts_since(
    persist: &PersistHandle,
    now: DateTime<Utc>,
) -> Result<DateTime<Utc>, PersistError> {
    crate::metrics::time_db("turn_examples_since", async move {
        let newest: Option<DateTime<Utc>> = sqlx::query_scalar(
            "SELECT max(decided_at) FROM decisions.learning_examples
              WHERE point = $1 AND source = $2 AND source_version = $3",
        )
        .bind(POINT)
        .bind(EXTRACTOR)
        .bind(facts::SOURCE_VERSION)
        .fetch_one(persist.pool())
        .await?;
        Ok(newest.map_or(now - HISTORY, |at| at.min(now) - LOOKED_AT_AGAIN))
    })
    .await
}

async fn turns_after(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    after: i64,
) -> Result<Vec<(i64, String)>, PersistError> {
    crate::metrics::time_db("turn_examples_turns", async move {
        Ok(sqlx::query_as(include_str!("turns.sql"))
            .bind(since)
            .bind(after)
            .bind(i64::try_from(TURNS_AT_ONCE).unwrap_or(200))
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

async fn read(
    persist: &PersistHandle,
    turns: Vec<(i64, String)>,
) -> Result<Vec<Turn>, PersistError> {
    let ids: Vec<i64> = turns.iter().map(|(id, _)| *id).collect();
    let mut groups: HashMap<i64, String> = turns.into_iter().collect();
    let contexts: Vec<JudgeTurnContext> = persist
        .eval()
        .fetch_judge_turn_contexts(&ids)
        .await?
        .iter()
        .filter_map(context_from_row)
        .collect();
    let wanted: Vec<Wanted> = contexts.iter().map(Wanted::of).collect();
    let mut found = evidence::load(persist, &wanted).await?;
    Ok(contexts
        .into_iter()
        .filter_map(|context| {
            Some(Turn {
                group_key: groups.remove(&context.turn_id)?,
                evidence: found.remove(&context.turn_id).unwrap_or_default(),
                context,
            })
        })
        .collect())
}

#[cfg(test)]
mod effects_tests;
#[cfg(test)]
mod tests;
