use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use chrono::{DateTime, Duration, Utc};
use regex::Regex;
use serde_json::Value;
use sqlx::types::Json;

use super::learning::{NewExample, SyncScope, Synced, made_from};
use super::proposal_queue::{POINT, Verdict};
use super::said::{found, is_hedged, own_words, pattern, sentences};
use crate::store::persistence::{PersistError, PersistHandle};

pub const TYPED_DISPOSITION: &str = "typed_disposition";
pub const VERSION: i32 = 1;
const LOOK_BACK: Duration = Duration::days(180);

static ACCEPT: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"\b(accept|approve)\b"));
static REJECT: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"\b(reject|decline)\b"));
static DUPLICATE: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"\bduplicates?\b"));
static NEGATED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"\b(not|never|no|none|neither|nor|without|cannot|(do|does|did|is|are|was|should|can|wo)n['\u{2019}]?t)\b",
    )
});
static PART: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r",|\band\b|\bbut\b|\bthen\b|&"));
static WORD: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"[a-z]+|\d+"));
static OF_DIRECTIVES: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"\bdirectives?\b"));
static OF_LESSONS: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"\blessons?\b"));
const DIRECTIVE: &str = "directive";
const LESSON: &str = "lesson";
const JOINS: [&str; 6] = ["and", "or", "both", "number", "no", "the"];
const LEADS: [&str; 6] = [
    "proposal",
    "proposals",
    "accept",
    "approve",
    "reject",
    "decline",
];

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct TypedRow {
    pub kind: String,
    pub id: i64,
    pub accepted: bool,
    pub settled_at: DateTime<Utc>,
    pub turn_id: i64,
    pub words: String,
    pub variant: String,
    pub axis: String,
    pub question_key: String,
    pub item_key: String,
    pub session_id: Option<i64>,
    pub group_key: String,
    pub decided_at: DateTime<Utc>,
    pub features: Option<Value>,
    pub incumbent: Option<String>,
    pub call: Value,
    pub origins: Json<Vec<Value>>,
}

fn verdicts_in(text: &str) -> Vec<Verdict> {
    [
        (&ACCEPT, Verdict::Accepted),
        (&REJECT, Verdict::Rejected),
        (&DUPLICATE, Verdict::Duplicate),
    ]
    .into_iter()
    .filter(|(word, _)| found(word, text))
    .map(|(_, verdict)| verdict)
    .collect()
}

fn leads_to_a_number(word: &str, kind: &str) -> bool {
    LEADS.contains(&word) || word.strip_suffix('s').unwrap_or(word) == kind
}

fn numbers_of(kind: &str, text: &str) -> BTreeSet<i64> {
    let lower = text.to_lowercase();
    let words = WORD.as_ref().into_iter().flat_map(|w| w.find_iter(&lower));
    let mut counts = true;
    let mut named = BTreeSet::new();
    for word in words.map(|word| word.as_str()) {
        if let Ok(number) = word.parse() {
            if counts {
                named.insert(number);
            }
        } else if !JOINS.contains(&word) {
            counts = leads_to_a_number(word, kind);
        }
    }
    named
}

fn verdict_in_sentence(sentence: &str, kind: &str, id: i64) -> Result<Option<Verdict>, ()> {
    let named = numbers_of(kind, sentence);
    let all = verdicts_in(sentence);
    if !named.contains(&id) || all.is_empty() {
        return Ok(None);
    }
    if found(&NEGATED, sentence) || is_hedged(sentence) {
        return Err(());
    }
    if all == [Verdict::Rejected, Verdict::Duplicate] {
        return if named.len() == 1 {
            Ok(Some(Verdict::Duplicate))
        } else {
            Err(())
        };
    }
    let parts: Vec<&str> = match PART.as_ref() {
        Some(part) => part.split(sentence).collect(),
        None => vec![sentence],
    };
    let mut in_force = None;
    for part in parts {
        let mut here = verdicts_in(part).into_iter();
        let first = here.next();
        if here.next().is_some() {
            return Err(());
        }
        in_force = first.or(in_force);
        if numbers_of(kind, part).contains(&id) {
            return in_force.map(Some).ok_or(());
        }
    }
    Ok(None)
}

fn kinds_in(text: &str) -> Vec<&'static str> {
    [(&OF_DIRECTIVES, DIRECTIVE), (&OF_LESSONS, LESSON)]
        .into_iter()
        .filter(|(word, _)| found(word, text))
        .map(|(_, kind)| kind)
        .collect()
}

pub fn disposition(words: &str, kind: &str, id: i64) -> Option<Verdict> {
    let own = own_words(words)?;
    if kinds_in(&own) != [kind] {
        return None;
    }
    let mut said: Option<Verdict> = None;
    for sentence in sentences(&own).iter().filter(|s| !s.asks) {
        match verdict_in_sentence(&sentence.text, kind, id) {
            Err(()) => return None,
            Ok(None) => {}
            Ok(Some(verdict)) if said.is_none_or(|before| before == verdict) => {
                said = Some(verdict);
            }
            Ok(Some(_)) => return None,
        }
    }
    said
}

fn example(row: &TypedRow, verdict: Verdict) -> Option<NewExample> {
    let features = row.features.as_ref()?.get(&row.question_key)?;
    features.as_object().filter(|named| !named.is_empty())?;
    let offered = &row.call["questions"][&row.question_key]["criteria"];
    offered.get(verdict.option())?;
    Some(NewExample {
        point: POINT.to_owned(),
        variant: row.variant.clone(),
        axis: row.axis.clone(),
        item_key: row.item_key.clone(),
        group_key: row.group_key.clone(),
        session_id: row.session_id,
        decided_at: row.decided_at,
        available_at: row.settled_at,
        features: features.clone(),
        target: verdict.option().to_owned(),
        incumbent: row.incumbent.clone(),
        ask: Some(made_from(row.call.clone(), row.origins.0.iter().cloned())),
        writer: "operator".to_owned(),
        source: TYPED_DISPOSITION.to_owned(),
        source_version: VERSION,
        source_key: format!("turn:{}/{}:{}", row.turn_id, row.kind, row.id),
    })
}

pub fn examples(rows: &[TypedRow]) -> Vec<NewExample> {
    let mut by_proposal: BTreeMap<&str, Vec<(&TypedRow, Verdict)>> = BTreeMap::new();
    for row in rows {
        let Some(verdict) = disposition(&row.words, &row.kind, row.id) else {
            continue;
        };
        by_proposal
            .entry(&row.item_key)
            .or_default()
            .push((row, verdict));
    }
    by_proposal
        .into_values()
        .filter_map(|said| {
            let different: BTreeSet<&str> = said.iter().map(|(_, v)| v.option()).collect();
            let (row, verdict) = *said.last()?;
            let agrees = different.len() == 1 && verdict.accepted() == row.accepted;
            agrees.then(|| example(row, verdict)).flatten()
        })
        .collect()
}

pub async fn sync(persist: &PersistHandle) -> Result<Synced, PersistError> {
    let since = Utc::now() - LOOK_BACK;
    let rows: Vec<TypedRow> = crate::metrics::time_db("proposal_typed_dispositions", async move {
        Ok::<_, PersistError>(
            sqlx::query_as(include_str!("proposal_said.sql"))
                .bind(since)
                .fetch_all(persist.pool())
                .await?,
        )
    })
    .await?;
    let scope = SyncScope {
        point: POINT.to_owned(),
        source: TYPED_DISPOSITION.to_owned(),
        source_version: VERSION,
        since,
    };
    super::store(persist)
        .sync_learning_examples(&scope, &examples(&rows))
        .await
}

#[cfg(test)]
#[path = "proposal_said_tests.rs"]
mod tests;
