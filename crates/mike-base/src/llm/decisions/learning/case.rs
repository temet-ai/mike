use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::beside::Beside;
use super::example::split_option;
use super::offered::Offered;
use super::only_compared::Ineligible;

pub const NONE: &str = "none";
pub const AN_OPTION: &str = "an option";

pub type Named = BTreeMap<String, f64>;

#[derive(Debug, Clone, PartialEq)]
pub enum Inputs {
    Plain(Named),
    PerOption(BTreeMap<String, Named>),
}

impl Inputs {
    pub fn of(features: &Value) -> Option<Self> {
        let mut plain = Named::new();
        let mut per_option: BTreeMap<String, Named> = BTreeMap::new();
        for (name, value) in features.as_object()? {
            let value = value.as_f64().filter(|value| value.is_finite())?;
            match split_option(name) {
                Some((option, name)) => {
                    let of_option = per_option.entry(option.to_owned()).or_default();
                    of_option.insert(name.to_owned(), value);
                }
                None => {
                    plain.insert(name.clone(), value);
                }
            }
        }
        if per_option.is_empty() {
            return Some(Self::Plain(plain));
        }
        for of_option in per_option.values_mut() {
            of_option.extend(plain.iter().map(|(name, value)| (name.clone(), *value)));
        }
        Some(Self::PerOption(per_option))
    }

    pub fn is_ranked(&self) -> bool {
        matches!(self, Self::PerOption(_))
    }
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Evidence {
    pub id: i64,
    pub item_key: String,
    pub group_key: String,
    pub family: Option<String>,
    pub decided_at: DateTime<Utc>,
    pub known_at: DateTime<Utc>,
    pub features: Value,
    pub target: String,
    pub incumbent: Option<String>,
    pub replayed: Option<String>,
    pub answerer: Option<String>,
    pub writer: String,
    pub source: String,
    pub source_version: i32,
    pub role: String,
    pub whole_point: bool,
    pub ask: Option<Value>,
    pub offered: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    pub id: i64,
    pub item_key: String,
    pub source: String,
    pub source_version: i32,
    pub group: usize,
    pub group_name: String,
    pub decided_at: DateTime<Utc>,
    pub known_at: DateTime<Utc>,
    pub inputs: Inputs,
    pub target: String,
    pub incumbent: Option<String>,
    pub reserved: bool,
    pub whole_point: bool,
    pub answerer: Option<String>,
    pub ask: Option<Value>,
    pub offered: Offered,
    pub beside: Option<Beside>,
}

impl Case {
    pub(super) fn only_trains(&self) -> bool {
        matches!(
            self.source.as_str(),
            super::observations::SOURCE | "lesson_past_hold"
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cases {
    pub(super) census: super::census::Census,
    pub rows: BTreeSet<i64>,
    pub usable: Vec<Case>,
    pub conflicting: usize,
    pub unreadable: usize,
    pub writers: BTreeMap<String, usize>,
    pub sources: BTreeMap<String, usize>,
    pub ineligible: Ineligible,
}

struct Groups {
    parent: Vec<usize>,
    names: HashMap<String, usize>,
}

impl Groups {
    fn named(&mut self, name: String) -> usize {
        let next = self.parent.len();
        let at = *self.names.entry(name).or_insert(next);
        if at == next {
            self.parent.push(next);
        }
        at
    }

    fn root(&mut self, mut at: usize) -> usize {
        while self.parent[at] != at {
            self.parent[at] = self.parent[self.parent[at]];
            at = self.parent[at];
        }
        at
    }

    fn join(&mut self, one: usize, other: usize) {
        let (one, other) = (self.root(one), self.root(other));
        self.parent[one.max(other)] = one.min(other);
    }

    fn connect<'a>(
        &mut self,
        key: &str,
        aliases: impl Iterator<Item = &'a String>,
        reserved: &BTreeSet<String>,
        held_back: &mut Vec<usize>,
    ) -> usize {
        let name = format!("item:{key}");
        let mut excluded = reserved.contains(&name);
        let item = self.named(name);
        for alias in aliases {
            excluded |= reserved.contains(alias);
            let other = self.named(alias.clone());
            self.join(item, other);
        }
        if excluded {
            held_back.push(item);
        }
        item
    }
}

fn strength(writer: &str) -> u8 {
    u8::from(writer != "operator")
}

fn agreed<'a>(rows: &[&'a Evidence]) -> Option<&'a Evidence> {
    let strongest = rows.iter().map(|row| strength(&row.writer)).min()?;
    let mut heard = rows.iter().filter(|row| strength(&row.writer) == strongest);
    let first = heard.next()?;
    heard
        .all(|row| row.target == first.target)
        .then_some(*first)
}

impl Evidence {
    pub fn group_name(&self) -> &str {
        self.family.as_deref().unwrap_or(&self.group_key)
    }
}

pub fn cases_of(rows: &[Evidence], reserved_groups: &BTreeSet<String>) -> Cases {
    grouped(rows, reserved_groups, super::census::Census::default())
}

pub(super) fn grouped(
    rows: &[Evidence],
    reserved_groups: &BTreeSet<String>,
    mut census: super::census::Census,
) -> Cases {
    let mut rows: Vec<&Evidence> = rows.iter().collect();
    rows.sort_by_key(|row| row.id);
    let mut groups = Groups {
        parent: Vec::new(),
        names: HashMap::new(),
    };
    let mut by_item: BTreeMap<&str, Vec<&Evidence>> = BTreeMap::new();
    let mut held_back = Vec::new();
    for row in &rows {
        let aliases = std::iter::once(&row.group_key).chain(row.family.iter());
        let item = groups.connect(&row.item_key, aliases, reserved_groups, &mut held_back);
        if row.role == "test_only" {
            held_back.push(item);
        }
        by_item.entry(&row.item_key).or_default().push(row);
    }
    census.groups = census
        .items
        .iter()
        .map(|item| {
            groups.connect(
                &item.item_key,
                item.group_keys.iter(),
                reserved_groups,
                &mut held_back,
            )
        })
        .collect();
    for group in &mut census.groups {
        *group = groups.root(*group);
    }
    let reserved: BTreeSet<usize> = held_back.into_iter().map(|at| groups.root(at)).collect();
    let mut group_names: BTreeMap<usize, &str> = BTreeMap::new();
    for row in &rows {
        let named = groups.named(row.group_key.clone());
        let name = group_names
            .entry(groups.root(named))
            .or_insert(row.group_name());
        *name = (*name).min(row.group_name());
    }
    let measured: BTreeSet<_> = census
        .items
        .iter()
        .filter_map(|item| item.example_id)
        .collect();
    let mut cases = Cases {
        census,
        rows: rows.iter().map(|row| row.id).collect(),
        ..Cases::default()
    };
    for (item, of_item) in by_item {
        let named = groups.named(format!("item:{item}"));
        let group = groups.root(named);
        let group = Group {
            at: group,
            name: group_names.get(&group).copied().unwrap_or_default(),
            reserved: reserved.contains(&group),
        };
        let best = of_item
            .iter()
            .copied()
            .find(|r| measured.contains(&r.id))
            .filter(|selected| of_item.iter().all(|row| row.target == selected.target));
        if let Some(measured) = best {
            cases.take(Some(measured), &[measured], &group);
        } else {
            cases.take(agreed(&of_item), &of_item, &group);
        }
    }
    cases.usable.sort_by_key(|case| (case.decided_at, case.id));
    cases
}

struct Group<'a> {
    at: usize,
    name: &'a str,
    reserved: bool,
}

impl Cases {
    fn take(&mut self, chosen: Option<&Evidence>, rows: &[&Evidence], group: &Group<'_>) {
        let Some(row) = chosen else {
            self.conflicting += 1;
            return;
        };
        let Some(inputs) = Inputs::of(&row.features) else {
            self.unreadable += 1;
            return;
        };
        *self.writers.entry(row.writer.clone()).or_default() += 1;
        *self.sources.entry(row.source.clone()).or_default() += 1;
        let answered = |answer: fn(&Evidence) -> &Option<String>| {
            rows.iter().find_map(|row| answer(row).clone())
        };
        self.usable.push(Case {
            id: row.id,
            item_key: row.item_key.clone(),
            source: row.source.clone(),
            source_version: row.source_version,
            group: group.at,
            group_name: group.name.to_owned(),
            decided_at: row.decided_at,
            known_at: row.known_at,
            inputs,
            target: row.target.clone(),
            incumbent: answered(|row| &row.replayed).or_else(|| answered(|row| &row.incumbent)),
            answerer: answered(|row| &row.answerer),
            reserved: group.reserved,
            whole_point: rows.iter().any(|row| row.whole_point),
            ask: rows.iter().find_map(|row| row.ask.clone()),
            offered: Offered::read(rows.iter().find_map(|row| row.offered.as_ref())),
            beside: None,
        });
    }
}

impl Case {
    pub fn answer_kind(&self) -> &str {
        if self.inputs.is_ranked() && self.target != NONE {
            AN_OPTION
        } else {
            &self.target
        }
    }
}

pub fn groups_in(cases: &[&Case]) -> BTreeSet<usize> {
    cases.iter().map(|case| case.group).collect()
}
