use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::bound::{Bound, downside};
use super::case::{Case, Evidence};
use super::compare::{Pair, doubt_after};
use super::evidence_store::Today;
use super::figures::pairs;
use super::model::Model;
use super::population::{Opportunity, population};
use super::reading::Reader;
use super::run_store::{Asked, InForce};
use super::split::Split;
use super::study::Setting;
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct Census {
    pub items: Vec<Opportunity>,
    pub groups: Vec<usize>,
    pub revision: String,
}

pub(super) async fn load(
    persist: &PersistHandle,
    asked: &Asked,
    today: &Today,
    rows: &[Evidence],
    current: Option<&InForce>,
    now: DateTime<Utc>,
) -> Result<Census, PersistError> {
    if rows.is_empty() || asked.trains_separately() {
        return Ok(Census::default());
    }
    let from = now - Duration::days(28);
    let items = population(persist, asked, today, from, now).await?;
    let revision = format!("{today:?}/{:?}", current.map(|model| model.artifact_id));
    Ok(Census {
        items,
        revision,
        groups: Vec::new(),
    })
}

impl Census {
    pub fn attach(&self, cases: &mut [Case], today: &Today, reader: Reader) {
        let mut positions: HashMap<_, _> = cases.iter_mut().map(|c| (c.id, c)).collect();
        for item in &self.items {
            if let Some(case) = item.example_id.and_then(|id| positions.remove(&id))
                && case.item_key == item.item_key
            {
                case.incumbent = baseline(item, reader).map(str::to_owned);
                case.answerer = case.incumbent.as_ref().map(|_| {
                    if item.status.as_deref() == Some("replayed") {
                        today.as_replayed.clone()
                    } else {
                        today.model.clone()
                    }
                });
            }
        }
    }

    pub fn groups_since(&self, from: DateTime<Utc>) -> impl Iterator<Item = usize> + '_ {
        self.since(from).map(|(_, group)| group)
    }

    fn since(&self, from: DateTime<Utc>) -> impl Iterator<Item = (&Opportunity, usize)> + '_ {
        self.items
            .iter()
            .zip(self.groups.iter().copied())
            .filter(move |(item, _)| item.first_asked_at >= from)
    }

    pub fn fingerprint(&self, digest: &mut Sha256, split: &Split<'_>) {
        digest.update(format!(
            "live-test-v1/{}:{:?}",
            self.revision, split.windows
        ));
        for (item, group) in self.since(split.windows.calibration_from) {
            digest.update(format!("\n{group}/{item:?}"));
        }
    }
}

pub(super) struct Sample<'a> {
    pub measured: Vec<&'a Case>,
    pub remaining: Vec<&'a Case>,
    pub observed: Vec<Pair>,
    pub bound: Option<Bound>,
    pub report: Value,
}

fn baseline(item: &Opportunity, reader: Reader) -> Option<&str> {
    if !matches!(
        item.status.as_deref(),
        Some("delivered" | "no_action" | "replayed")
    ) {
        return None;
    }
    match reader {
        Reader::OneAnswer => item.answer.as_deref(),
        Reader::InItsCall(_) | Reader::WholeCall(_) => item.effective.as_deref(),
    }
}

fn can_read(case: &Case, setting: &Setting<'_>, fitted: &Model) -> bool {
    let known = |model| setting.reader.applied(model, case).is_some();
    known(fitted) && setting.in_force.is_none_or(known)
}

fn unique<'a>(test: &[&'a Case]) -> HashMap<i64, &'a Case> {
    test.iter()
        .filter(|c| !c.source.starts_with("blind_check"))
        .map(|case| (case.id, *case))
        .collect()
}

impl<'a> Sample<'a> {
    pub fn of(split: &Split<'a>, setting: &Setting<'_>, fitted: &Model, seed: u64) -> Self {
        let Some(live) = split.census else {
            let (measured, remaining): (Vec<_>, Vec<_>) =
                split.test.iter().copied().partition(|c| c.whole_point);
            let observed = pairs(&measured, setting.reader, fitted, setting.in_force);
            return Self {
                measured,
                remaining,
                observed,
                bound: None,
                report: Value::Null,
            };
        };
        let by_id = unique(&split.test);
        let mut measured = Vec::new();
        let mut used = HashSet::new();
        let mut unknown = Vec::new();
        let mut no_reference = 0;
        let mut no_context = 0;
        let mut yes_no = true;
        for (item, group) in live.since(split.windows.test_from) {
            yes_no &= item.yes_no;
            let Some(&case) = item.example_id.and_then(|id| by_id.get(&id)).filter(|c| {
                c.item_key == item.item_key && c.group == group && !used.contains(&c.id)
            }) else {
                unknown.push(group);
                continue;
            };
            let before = baseline(item, setting.reader);
            if before.is_none() || before != case.incumbent.as_deref() {
                no_reference += 1;
                unknown.push(group);
            } else if !can_read(case, setting, fitted) {
                no_context += 1;
                unknown.push(group);
            } else {
                used.insert(case.id);
                measured.push(case);
            }
        }
        let remaining = split
            .test
            .iter()
            .copied()
            .filter(|case| !used.contains(&case.id))
            .collect();
        let observed = pairs(&measured, setting.reader, fitted, setting.in_force);
        let kinds = ["true", "false"];
        let bound = downside(
            &observed,
            &unknown,
            setting.policy,
            doubt_after(setting.looks),
            seed,
            yes_no.then_some(kinds.as_slice()),
        );
        let report = json!({
            "eligible": observed.len() + unknown.len(),
            "paired": observed.len(),
            "example_ids": measured.iter().map(|case| case.id).collect::<Vec<_>>(),
            "no_outcome": unknown.len() - no_reference - no_context,
            "no_reference": no_reference,
            "no_context": no_context,
            "worst_case": bound,
        });
        Self {
            measured,
            remaining,
            observed,
            bound: Some(bound),
            report,
        }
    }
}
