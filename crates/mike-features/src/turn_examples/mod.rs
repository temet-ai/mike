mod asked_act;
mod claims;
pub mod composers;
mod earlier;
pub mod facts;
mod links;
mod live;
mod natural;
mod outcomes;
pub mod rebuild;
mod reopened;
mod said_outright;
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
use earlier::EarlierTurns;
use facts::Funnel;
use live::LiveAnswers;
use natural::Natural;

const HISTORY: Duration = Duration::days(45);
const LOOKED_AT_AGAIN: Duration = Duration::days(3);
const CANDIDATES_AT_ONCE: usize = 500;
const TURNS_AT_ONCE: usize = 50;
const RECENT_TURNS: &str = concat!(
    include_str!("recent_turns.sql"),
    include_str!("standing.sql")
);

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
    pub natural: Synced,
    pub compared: usize,
    pub reopened: u64,
    pub earlier: EarlierTurns,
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

#[derive(Default)]
struct Gathered {
    settled: Vec<NewExample>,
    natural: Natural,
}

async fn look_at(
    persist: &PersistHandle,
    batch: Vec<(i64, String)>,
    gathered: &mut Gathered,
    report: &mut TurnExampleReport,
) -> Result<(), PersistError> {
    let mut observations = Vec::new();
    let turns = read(persist, batch).await?;
    for turn in &turns {
        let found = facts::found(turn, &mut report.funnel);
        gathered.settled.extend(found.examples);
        observations.extend(found.observations);
    }
    let live = LiveAnswers::about(persist, &turns).await?;
    let made = outcomes::made_in(persist, &natural::with_calls(&turns)).await?;
    for turn in &turns {
        gathered.natural.add(turn, &live, &made);
    }
    observations.append(&mut gathered.natural.observations);
    report.observed += trace::observe(persist, &observations).await?;
    Ok(())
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
    let mut gathered = Gathered::default();
    let mut looked_at = Vec::new();
    let mut after = 0;
    loop {
        let page = candidates_after(persist, since, after, CANDIDATES_AT_ONCE).await?;
        let Some(last) = page.last else {
            break;
        };
        after = last;
        for batch in page.standing.chunks(TURNS_AT_ONCE) {
            look_at(persist, batch.to_vec(), &mut gathered, &mut report).await?;
        }
        looked_at.extend(page.looked_at);
    }
    let pointed = links::pointed(persist, since, now).await?;
    report.observed += trace::observe(persist, &pointed.observations).await?;
    gathered.natural.take_all(pointed.examples);
    let of_receipts = (EXTRACTOR, facts::SOURCE_VERSION);
    report.facts = store(persist, POINT, of_receipts, since, &gathered.settled).await?;
    report.compared = gathered.natural.compared;
    report.natural = store_natural(persist, since, &gathered.natural.examples).await?;
    let given = gathered.settled.iter().chain(&gathered.natural.examples);
    let given = given.map(NewExample::key).collect();
    report.reopened = reopened::withdraw(persist, &looked_at, &given).await?;
    report.reopened += reopened::look_again(persist).await?.withdrawn;
    log(&report);
    report.earlier = earlier::look_back(persist, since).await?;
    Ok(report)
}

fn log(report: &TurnExampleReport) {
    tracing::info!(
        turns = report.funnel.turns,
        settled = ?report.funnel.settled,
        unknown = %facts::unknown_json(&report.funnel),
        effects = report.effects,
        observed = report.observed,
        facts = ?report.facts,
        natural = ?report.natural,
        beside_a_live_answer = report.compared,
        reopened = report.reopened,
        "turn evidence collected"
    );
}

async fn store_natural(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    examples: &[NewExample],
) -> Result<Synced, PersistError> {
    let mut synced = Synced::default();
    for (point, source) in natural::SOURCES {
        let own: Vec<NewExample> = examples
            .iter()
            .filter(|example| (example.point.as_str(), example.source.as_str()) == (point, source))
            .cloned()
            .collect();
        let version = natural::SOURCE_VERSION;
        synced = synced.and(store(persist, point, (source, version), since, &own).await?);
    }
    Ok(synced)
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
        let newest: Vec<Option<DateTime<Utc>>> = sqlx::query_scalar(
            "SELECT max(e.decided_at)
               FROM unnest($2::text[], $3::int[]) AS s (source, version)
               LEFT JOIN decisions.learning_examples e
                 ON e.point = $1 AND e.source = s.source AND e.source_version = s.version
              GROUP BY s.source",
        )
        .bind(POINT)
        .bind(vec![EXTRACTOR.to_owned(), natural::STORED_LAST.to_owned()])
        .bind(vec![facts::SOURCE_VERSION, natural::SOURCE_VERSION])
        .fetch_all(persist.pool())
        .await?;
        let of_each = newest.into_iter().collect::<Option<Vec<_>>>();
        let oldest = of_each.and_then(|newest| newest.into_iter().min());
        let again = oldest.map(|at| at.min(now) - LOOKED_AT_AGAIN);
        Ok(again.map_or(now - HISTORY, |at| at.max(now - HISTORY)))
    })
    .await
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Candidates {
    last: Option<i64>,
    looked_at: Vec<i64>,
    standing: Vec<(i64, String)>,
}

impl Candidates {
    fn of(page: Vec<(i64, Option<String>)>) -> Self {
        Self {
            last: page.last().map(|(turn, _)| *turn),
            looked_at: page.iter().map(|(turn, _)| *turn).collect(),
            standing: page
                .into_iter()
                .filter_map(|(turn, group_key)| Some((turn, group_key?)))
                .collect(),
        }
    }
}

async fn candidates_after(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    after: i64,
    at_once: usize,
) -> Result<Candidates, PersistError> {
    crate::metrics::time_db("turn_examples_turns", async move {
        let page = sqlx::query_as(RECENT_TURNS)
            .bind(since)
            .bind(after)
            .bind(i64::try_from(at_once).unwrap_or(i64::MAX))
            .fetch_all(persist.pool())
            .await?;
        Ok(Candidates::of(page))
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
mod candidates_tests;
#[cfg(test)]
mod effects_tests;
#[cfg(test)]
mod natural_db_tests;
#[cfg(test)]
mod tests;
