use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{ACCEPT, POINT};
use crate::llm::decisions::trace::{Observation, Seen, observe};
use crate::store::persistence::{PersistError, PersistHandle};

pub const FIRST_PAGE: usize = 10;
pub const DRAWN: usize = 2;
pub const OVERDUE_FIRST: usize = 3;
pub const OVERDUE_DAYS: i64 = 21;
pub const SUGGESTED: &str = "suggested";
pub const SHUFFLED: &str = "shuffled";
pub const OLDEST_FIRST: &str = "oldest_first";
pub const DECISION_SOURCE: &str = "operator_decision";
const RECORDED: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub decided: bool,
    pub id: i64,
    pub since: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shown {
    pub id: i64,
    pub position: i32,
    pub ordering: &'static str,
    pub chance: f64,
    pub accept: Option<f64>,
}

fn drawn_by(id: i64, now: DateTime<Utc>) -> [u8; 32] {
    Sha256::digest(format!("{}/{id}", now.format("%Y-%m-%d")).as_bytes()).into()
}

fn overdue(place: &Place, now: DateTime<Utc>) -> bool {
    place
        .since
        .is_some_and(|since| (now - since).num_days() >= OVERDUE_DAYS)
}

fn ranked(
    mut open: Vec<Place>,
    suggested: &BTreeMap<i64, f64>,
    now: DateTime<Utc>,
) -> Vec<(Place, &'static str, f64)> {
    open.sort_by_key(|p| p.id);
    if suggested.is_empty() {
        return open.into_iter().map(|p| (p, OLDEST_FIRST, 1.0)).collect();
    }
    let mut waited: Vec<Place> = open.iter().copied().filter(|p| overdue(p, now)).collect();
    waited.sort_by_key(|p| (p.since, p.id));
    waited.truncate(OVERDUE_FIRST);
    open.retain(|p| !waited.contains(p));
    open.sort_by(|a, b| {
        let chance = |p: &Place| suggested.get(&p.id).copied().unwrap_or(-1.0);
        chance(b).total_cmp(&chance(a)).then(a.id.cmp(&b.id))
    });
    let mut order: Vec<(Place, &'static str, f64)> = waited
        .into_iter()
        .map(|p| (p, OLDEST_FIRST, 1.0))
        .chain(open.into_iter().map(|p| (p, SUGGESTED, 1.0)))
        .collect();
    draw_from_below(&mut order, now);
    order
}

fn draw_from_below(order: &mut Vec<(Place, &'static str, f64)>, now: DateTime<Utc>) {
    let below = order.len().saturating_sub(FIRST_PAGE);
    if below == 0 {
        return;
    }
    let taken = DRAWN.min(below);
    let lower = order.split_off(FIRST_PAGE);
    let mut picked: Vec<i64> = lower.iter().map(|(place, ..)| place.id).collect();
    picked.sort_by_key(|id| drawn_by(*id, now));
    picked.truncate(taken);
    let (drawn, rest): (Vec<_>, Vec<_>) = lower
        .into_iter()
        .partition(|(place, ..)| picked.contains(&place.id));
    let displaced = order.split_off(FIRST_PAGE - taken);
    let chance = taken as f64 / below as f64;
    order.extend(
        drawn
            .into_iter()
            .map(|(place, ..)| (place, SHUFFLED, chance)),
    );
    order.extend(displaced);
    order.extend(rest);
}

pub fn arrange<T>(
    rows: &mut [T],
    suggested: &BTreeMap<i64, f64>,
    now: DateTime<Utc>,
    place: impl Fn(&T) -> Place,
) -> Vec<Shown> {
    let open = rows.iter().map(&place).filter(|p| !p.decided).collect();
    let order = ranked(open, suggested, now);
    let at: BTreeMap<i64, usize> = order
        .iter()
        .enumerate()
        .map(|(index, (place, ..))| (place.id, index))
        .collect();
    rows.sort_by_key(|row| {
        let place = place(row);
        if place.decided {
            usize::MAX
        } else {
            at.get(&place.id).copied().unwrap_or(usize::MAX - 1)
        }
    });
    order
        .into_iter()
        .take(RECORDED)
        .enumerate()
        .map(|(index, (place, ordering, chance))| Shown {
            id: place.id,
            position: i32::try_from(index + 1).unwrap_or(i32::MAX),
            ordering,
            chance,
            accept: suggested
                .get(&place.id)
                .copied()
                .filter(|_| ordering != SHUFFLED),
        })
        .collect()
}

pub fn visible_guesses(shown: &[Shown]) -> BTreeMap<i64, f64> {
    shown
        .iter()
        .filter_map(|s| Some((s.id, s.accept?)))
        .collect()
}

const RECORD: &str = "INSERT INTO memory.proposal_impressions
        (list, subject, position, ordering, chance, accept, attempt_id)
 SELECT $1, $2 || ':' || s.id, s.position, s.ordering, s.chance, s.accept,
        (SELECT a.attempt FROM jsonb_to_recordset($4) AS a(id bigint, attempt uuid) WHERE a.id = s.id)
   FROM jsonb_to_recordset($3) AS s(
        id bigint, position integer, ordering text, chance float8, accept float8)
  WHERE NOT EXISTS (
        SELECT 1 FROM memory.proposal_impressions i
         WHERE i.subject = $2 || ':' || s.id AND i.position = s.position
           AND i.ordering = s.ordering AND i.shown_at > now() - interval '1 hour')";

pub async fn record_impressions(
    persist: &PersistHandle,
    kind: &str,
    shown: &[Shown],
    attempts: &BTreeMap<i64, Uuid>,
) -> Result<u64, PersistError> {
    if shown.is_empty() {
        return Ok(0);
    }
    let attempts: Vec<_> = attempts
        .iter()
        .map(|(id, attempt)| json!({ "id": id, "attempt": attempt }))
        .collect();
    crate::metrics::time_db("record_proposal_impressions", async move {
        Ok(sqlx::query(RECORD)
            .bind(Uuid::new_v4())
            .bind(kind)
            .bind(json!(shown))
            .bind(json!(attempts))
            .execute(persist.pool())
            .await?
            .rows_affected())
    })
    .await
}

pub fn spawn_record(
    persist: &PersistHandle,
    kind: &'static str,
    shown: Vec<Shown>,
    attempts: BTreeMap<i64, Uuid>,
) {
    let persist = persist.clone();
    tokio::spawn(async move {
        if let Err(error) = record_impressions(&persist, kind, &shown, &attempts).await {
            tracing::warn!(%error, kind, "proposals: what the list showed could not be stored");
        }
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Accepted,
    Rejected,
    Duplicate,
}

impl Verdict {
    pub fn option(self) -> &'static str {
        match self {
            Self::Accepted => ACCEPT,
            Self::Rejected => "reject",
            Self::Duplicate => "duplicate",
        }
    }

    pub fn accepted(self) -> bool {
        self == Self::Accepted
    }
}

const LAST_SHOWN: &str = "SELECT accept, chance, ordering, position
   FROM memory.proposal_impressions
  WHERE subject = $1 ORDER BY shown_at DESC, id DESC LIMIT 1";

pub async fn observe_decision(
    persist: &PersistHandle,
    (kind, id): (&str, i64),
    axis: &str,
    verdict: Verdict,
) -> Result<i64, PersistError> {
    let last: Option<(Option<f64>, f64, String, i32)> = sqlx::query_as(LAST_SHOWN)
        .bind(format!("{kind}:{id}"))
        .fetch_optional(persist.pool())
        .await?;
    let now = Utc::now();
    let observation = Observation {
        point: POINT.to_owned(),
        axis: axis.to_owned(),
        item_key: item_key(kind, id),
        state: Seen::Settled,
        value: Some(verdict.option().to_owned()),
        writer: "operator",
        source: DECISION_SOURCE,
        source_version: 1,
        source_key: format!("{kind}:{id}"),
        assisted: last.as_ref().is_some_and(|(accept, ..)| accept.is_some()),
        partial: last.is_none(),
        observed_at: now,
        available_at: now,
        detail: json!({
            "shown": last.is_some(),
            "chance": last.as_ref().map(|(_, chance, ..)| chance),
            "ordering": last.as_ref().map(|(_, _, ordering, _)| ordering),
            "position": last.as_ref().map(|(.., position)| position),
        }),
        withdrawn: false,
    };
    observe(persist, &[observation]).await
}

pub fn item_key(kind: &str, id: i64) -> String {
    format!("review:{kind}:{id}")
}

#[cfg(test)]
#[path = "proposal_list_tests.rs"]
mod tests;
