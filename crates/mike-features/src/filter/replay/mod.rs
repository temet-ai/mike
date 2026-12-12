mod cache_control;
#[cfg(test)]
mod cache_control_tests;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use bytes::Bytes;
use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::state_store::{MemoKind, MemoView, Read};
const BILLING_HEADER: &str = "x-anthropic-billing-header";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MutableRegion {
    start: usize,
    end: usize,
    boundary: Option<usize>,
}

#[derive(Deserialize)]
struct BlockScope<'a> {
    #[serde(borrow, default)]
    cache_control: Option<CacheControl<'a>>,
}

#[derive(Deserialize)]
struct CacheControl<'a> {
    #[serde(borrow, default)]
    scope: Option<&'a str>,
}

fn is_globally_scoped(block: &RawValue) -> bool {
    serde_json::from_str::<BlockScope<'_>>(block.get())
        .ok()
        .and_then(|b| b.cache_control.and_then(|cc| cc.scope))
        == Some("global")
}

#[derive(Deserialize)]
struct BlockText<'a> {
    #[serde(borrow, default)]
    text: Option<std::borrow::Cow<'a, str>>,
}

fn is_billing_header(block: &RawValue) -> bool {
    serde_json::from_str::<BlockText<'_>>(block.get())
        .ok()
        .and_then(|b| b.text)
        .is_some_and(|text| text.starts_with(BILLING_HEADER))
}

fn protected_prefix(blocks: &[&RawValue]) -> Option<usize> {
    blocks
        .iter()
        .rposition(|b| is_globally_scoped(b))
        .or_else(|| blocks.first().filter(|b| is_billing_header(b)).map(|_| 0))
}

fn locate_mutable_region(raw: &[u8]) -> Option<MutableRegion> {
    mutable_blocks(raw).map(|(region, _)| region)
}

fn mutable_blocks(raw: &[u8]) -> Option<(MutableRegion, Vec<&RawValue>)> {
    let top: HashMap<&str, &RawValue> = serde_json::from_slice(raw).ok()?;
    let system: &RawValue = top.get("system")?;
    let blocks: Vec<&RawValue> = serde_json::from_str(system.get()).ok()?;
    let last = blocks.len().checked_sub(1)?;

    let base = raw.as_ptr() as usize;
    let span = |rv: &RawValue| {
        let text = rv.get();
        let start = text.as_ptr() as usize - base;
        (start, start + text.len())
    };

    let boundary = protected_prefix(&blocks);
    let (start, end) = match boundary {
        Some(b) if b == last => {
            let e = span(blocks[b]).1;
            (e, e)
        }
        Some(b) => (span(blocks[b]).1, span(blocks[last]).1),
        None => (span(blocks[0]).0, span(blocks[last]).1),
    };
    let first_mutable = boundary.map_or(0, |b| b + 1);
    let mutable = blocks.get(first_mutable..).unwrap_or_default().to_vec();
    let region = MutableRegion {
        start,
        end,
        boundary,
    };
    Some((region, mutable))
}

pub fn carries_session_system(raw: &[u8]) -> bool {
    locate_mutable_region(raw).is_some_and(|region| region.start < region.end)
}

pub fn ruleset_fingerprint(cfg: &super::FilterConfig, project_id: Option<i64>) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    project_id.hash(&mut hasher);
    for rule in cfg
        .rules
        .iter()
        .filter(|r| super::rule_applies(r, project_id))
    {
        rule.id.hash(&mut hasher);
        rule.updated_at.hash(&mut hasher);
    }
    hasher.finish()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemReplay {
    #[serde(with = "as_text")]
    source: Vec<u8>,
    #[serde(with = "as_text")]
    replacement: Vec<u8>,
    controls: Option<cache_control::ControlMap>,
    firing_rule_ids: Vec<i64>,
    fingerprint: u64,
    #[serde(default)]
    scope: ReplayScope,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
enum ReplayScope {
    #[default]
    Legacy,
    Global,
    Project(i64),
}

impl SystemReplay {
    pub fn capture(
        original: &[u8],
        filtered: &[u8],
        firing_rule_ids: &[i64],
        fingerprint: u64,
    ) -> Option<Self> {
        let (o, source_blocks) = mutable_blocks(original)?;
        let (f, replacement_blocks) = mutable_blocks(filtered)?;
        if o.boundary != f.boundary {
            return None;
        }
        let source = original.get(o.start..o.end)?.to_vec();
        let replacement = filtered.get(f.start..f.end)?.to_vec();
        if source == replacement {
            return None;
        }
        let controls = cache_control::ControlMap::capture(
            &source_blocks,
            filtered,
            f.start,
            &replacement_blocks,
        );
        Some(Self {
            source,
            replacement,
            controls,
            firing_rule_ids: firing_rule_ids.to_vec(),
            fingerprint,
            scope: ReplayScope::Legacy,
        })
    }

    pub(super) fn scoped(mut self, cfg: &super::FilterConfig) -> Self {
        self.scope = cfg
            .rules
            .iter()
            .filter(|rule| self.firing_rule_ids.contains(&rule.id))
            .find_map(|rule| rule.project_id)
            .map_or(ReplayScope::Global, ReplayScope::Project);
        self
    }

    pub(super) fn applies_to(&self, cfg: &super::FilterConfig, project: Option<i64>) -> bool {
        match self.scope {
            ReplayScope::Global => true,
            ReplayScope::Project(owner) => project == Some(owner),
            ReplayScope::Legacy => self.firing_rule_ids.iter().all(|id| {
                cfg.rules
                    .iter()
                    .any(|rule| rule.id == *id && super::project_scope_matches(rule, project))
            }),
        }
    }

    pub fn firing_rule_ids(&self) -> &[i64] {
        &self.firing_rule_ids
    }

    pub fn matches_ruleset(&self, fingerprint: u64) -> bool {
        self.fingerprint == fingerprint
    }

    pub fn apply(&self, raw: &[u8]) -> Option<Bytes> {
        let (region, blocks) = mutable_blocks(raw)?;
        let incoming = raw.get(region.start..region.end)?;
        let retargeted;
        let replacement = if incoming == self.source.as_slice() {
            self.replacement.as_slice()
        } else {
            retargeted = self
                .controls
                .as_ref()?
                .retarget(&self.replacement, raw, &blocks)?;
            retargeted.as_slice()
        };
        let mut out = Vec::with_capacity(raw.len() - incoming.len() + replacement.len());
        out.extend_from_slice(&raw[..region.start]);
        out.extend_from_slice(replacement);
        out.extend_from_slice(&raw[region.end..]);
        Some(Bytes::from(out))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum ReplayMemo {
    Unfiltered,
    Replay {
        replay: SystemReplay,
        written_at: DateTime<Utc>,
    },
}

static REPLAYS: MemoView<ReplayMemo> = MemoView::new(MemoKind::FilterReplay);

const KEPT_AFTER_LAST_USE: TimeDelta = TimeDelta::hours(1);
const REFRESH_AFTER: TimeDelta = TimeDelta::minutes(10);

#[derive(Debug, Default)]
pub struct ReplayRegistry;

impl ReplayRegistry {
    pub fn new() -> Self {
        Self
    }

    pub fn is_unfiltered(&self, session_id: &str) -> bool {
        matches!(
            REPLAYS.get(session_id, ""),
            Read::Known(Some(memo)) if matches!(*memo, ReplayMemo::Unfiltered)
        )
    }

    pub fn mark_unfiltered(&self, session_id: &str) {
        let now = Utc::now();
        REPLAYS.put(
            session_id,
            "",
            ReplayMemo::Unfiltered,
            Some(now + KEPT_AFTER_LAST_USE),
        );
    }

    pub fn has(&self, session_id: &str) -> bool {
        self.get(session_id).is_some()
    }

    pub fn get(&self, session_id: &str) -> Option<Arc<SystemReplay>> {
        let Read::Known(Some(memo)) = REPLAYS.get(session_id, "") else {
            return None;
        };
        let ReplayMemo::Replay { replay, written_at } = memo.as_ref() else {
            return None;
        };
        if Utc::now() - *written_at >= REFRESH_AFTER {
            self.insert(session_id, replay.clone());
        }
        Some(Arc::new(replay.clone()))
    }

    pub fn insert(&self, session_id: &str, replay: SystemReplay) {
        let now = Utc::now();
        REPLAYS.put(
            session_id,
            "",
            ReplayMemo::Replay {
                replay,
                written_at: now,
            },
            Some(now + KEPT_AFTER_LAST_USE),
        );
    }
}

mod as_text {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        let text = std::str::from_utf8(bytes).map_err(serde::ser::Error::custom)?;
        serializer.serialize_str(text)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        Ok(String::deserialize(deserializer)?.into_bytes())
    }
}
