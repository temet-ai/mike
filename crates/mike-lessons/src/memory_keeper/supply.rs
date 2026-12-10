use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use super::block::{Block, render};
use super::pick::decide;
use super::resolve::{Pick, Resolution, ResolveInput, SessionFacts, ThreadFacts, resolve};
use super::snapshot::{KeeperSnapshot, ProjectThreads};
use crate::llm::decisions::env::DecisionEnv;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carrier {
    Tether,
    Mod,
    Proxy,
}

impl Carrier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tether => "tether",
            Self::Mod => "mod",
            Self::Proxy => "proxy",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SupplyRequest<'a> {
    pub session: Uuid,
    pub project_id: Option<i64>,
    pub prompt: Option<&'a str>,
    pub cwd: Option<&'a str>,
    pub branch: Option<&'a str>,
    pub recent: Vec<&'a str>,
    pub carrier: Carrier,
    pub now: DateTime<Utc>,
    pub seen: BTreeMap<i64, i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SupplyRecord {
    pub session: Uuid,
    pub thread_slug: Option<String>,
    pub thread_id: Option<i64>,
    pub content_hash: Option<String>,
    pub carrier: Carrier,
    pub resolution: &'static str,
    pub signals: Value,
    pub block_hash: Option<String>,
    pub card_text: Option<String>,
    pub score: Option<f64>,
    pub chance: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Supply {
    pub block: Option<Block>,
    pub record: Option<SupplyRecord>,
    pub delivered: Option<(i64, i64)>,
}

impl Supply {
    fn nothing() -> Self {
        Self::default()
    }

    pub fn session_current(&self) -> bool {
        self.record
            .as_ref()
            .is_some_and(|record| record.resolution == SESSION_CURRENT)
    }
}

pub const SESSION_CURRENT: &str = "session_current";

fn has_news(project: &ProjectThreads, request: &SupplyRequest<'_>, pick: &Pick) -> bool {
    project.entry(&pick.slug).is_none_or(|entry| {
        entry
            .log
            .has_news_for(request.session, request.seen.get(&entry.thread_id).copied())
    })
}

fn gate(
    project: &ProjectThreads,
    request: &SupplyRequest<'_>,
    resolution: Resolution,
) -> (Resolution, bool) {
    match resolution {
        Resolution::One(pick) if !has_news(project, request, &pick) => {
            (Resolution::One(pick), true)
        }
        Resolution::Several(picks) => {
            let (news, current): (Vec<Pick>, Vec<Pick>) = picks
                .into_iter()
                .partition(|pick| has_news(project, request, pick));
            if news.is_empty() {
                (Resolution::Several(current), true)
            } else {
                (Resolution::Several(news), false)
            }
        }
        other => (other, false),
    }
}

fn delivered(project: &ProjectThreads, resolution: &Resolution) -> Option<(i64, i64)> {
    let Resolution::One(pick) = resolution else {
        return None;
    };
    let entry = project.entry(&pick.slug)?;
    Some((entry.thread_id, entry.log.latest_ord?))
}

fn plan<'a>(
    snapshot: &'a KeeperSnapshot,
    request: &SupplyRequest<'_>,
) -> Option<(&'a ProjectThreads, Vec<ThreadFacts>)> {
    let project = snapshot.projects.get(&request.project_id?)?.as_ref();
    let threads = project.facts();
    (!threads.is_empty()).then_some((project, threads))
}

fn resolve_input<'a>(
    request: &'a SupplyRequest<'a>,
    threads: &'a [ThreadFacts],
) -> ResolveInput<'a> {
    ResolveInput {
        prompt: request.prompt,
        session: SessionFacts {
            session_uuid: request.session,
            cwd: request.cwd,
            branch: request.branch,
            recent_turn_text: request.recent.clone(),
        },
        threads,
        now: request.now,
    }
}

pub fn supply(snapshot: &KeeperSnapshot, request: &SupplyRequest<'_>) -> Supply {
    let Some((project, threads)) = plan(snapshot, request) else {
        return Supply::nothing();
    };
    let resolution = resolve(&resolve_input(request, &threads));
    finish(project, request, resolution, None)
}

pub async fn supply_decided(
    env: Option<&DecisionEnv>,
    snapshot: &KeeperSnapshot,
    request: &SupplyRequest<'_>,
) -> Supply {
    let Some((project, threads)) = plan(snapshot, request) else {
        return Supply::nothing();
    };
    let input = resolve_input(request, &threads);
    let decided = decide(env, &input, resolve(&input)).await;
    finish(project, request, decided.resolution, decided.record_id)
}

fn finish(
    project: &ProjectThreads,
    request: &SupplyRequest<'_>,
    resolution: Resolution,
    decision_record_id: Option<i64>,
) -> Supply {
    let (resolution, current) = gate(project, request, resolution);
    let block = if current {
        None
    } else {
        render(project, &resolution, request.now)
    };
    let record = SupplyRecord {
        session: request.session,
        thread_slug: single_slug(&resolution),
        thread_id: single_slug(&resolution)
            .and_then(|slug| project.entry(&slug).map(|entry| entry.thread_id)),
        content_hash: single_slug(&resolution)
            .and_then(|slug| project.entry(&slug).map(|entry| entry.content_hash.clone()))
            .or_else(|| block.as_ref().map(|b| b.hash.clone())),
        carrier: request.carrier,
        resolution: if current {
            SESSION_CURRENT
        } else {
            resolution_name(&resolution)
        },
        signals: signals_json(&resolution, decision_record_id),
        block_hash: block.as_ref().map(|b| b.hash.clone()),
        card_text: block.as_ref().map(|b| b.text.clone()),
        score: best_score(&resolution),
        chance: 1.0,
    };
    Supply {
        delivered: block.as_ref().and_then(|_| delivered(project, &resolution)),
        block,
        record: Some(record),
    }
}

fn single_slug(resolution: &Resolution) -> Option<String> {
    match resolution {
        Resolution::One(pick) => Some(pick.slug.clone()),
        Resolution::Several(_) | Resolution::None => None,
    }
}

fn best_score(resolution: &Resolution) -> Option<f64> {
    match resolution {
        Resolution::One(pick) => Some(pick.score),
        Resolution::Several(picks) => picks.iter().map(|p| p.score).reduce(f64::max),
        Resolution::None => None,
    }
}

fn resolution_name(resolution: &Resolution) -> &'static str {
    match resolution {
        Resolution::One(_) => "one",
        Resolution::Several(_) => "several",
        Resolution::None => "none",
    }
}

fn signals_json(resolution: &Resolution, decision_record_id: Option<i64>) -> Value {
    let picks = match resolution {
        Resolution::One(pick) => std::slice::from_ref(pick),
        Resolution::Several(picks) => picks.as_slice(),
        Resolution::None => &[],
    };
    Value::Array(
        picks
            .iter()
            .map(|pick| {
                let mut row = json!({
                    "slug": pick.slug,
                    "score": pick.score,
                    "signals": pick.signals.iter().map(|s| format!("{s:?}")).collect::<Vec<_>>(),
                });
                if let (Some(id), Some(map)) = (decision_record_id, row.as_object_mut()) {
                    map.insert("decision_record_id".to_owned(), json!(id));
                }
                row
            })
            .collect(),
    )
}

#[cfg(test)]
#[path = "supply_tests.rs"]
mod tests;
