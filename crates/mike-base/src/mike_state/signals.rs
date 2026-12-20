use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use uuid::Uuid;

use super::cache::MikeState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Topic {
    RequestError,
    Machine,
    Link,
    Dependency,
    Role,
    Settings,
}

impl Topic {
    pub const ALL: [Topic; 6] = [
        Topic::RequestError,
        Topic::Machine,
        Topic::Link,
        Topic::Dependency,
        Topic::Role,
        Topic::Settings,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Topic::RequestError => "request_error",
            Topic::Machine => "machine",
            Topic::Link => "link",
            Topic::Dependency => "dependency",
            Topic::Role => "role",
            Topic::Settings => "settings",
        }
    }

    pub fn from_code(code: &str) -> Option<Topic> {
        Topic::ALL.into_iter().find(|topic| topic.code() == code)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Signal {
    pub topic: Topic,
    pub machine: Option<Uuid>,
    pub name: String,
}

impl Signal {
    fn new(topic: Topic, machine: Option<Uuid>, name: &str) -> Self {
        Self {
            topic,
            machine,
            name: name.to_owned(),
        }
    }

    pub fn request_error() -> Self {
        Self::new(Topic::RequestError, None, "")
    }

    pub fn same_thing(&self, other: &Signal) -> bool {
        self.topic == other.topic
            && self.name == other.name
            && (self.topic == Topic::Role || self.machine == other.machine)
    }
}

type Holding = (Option<Uuid>, String);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    up: BTreeMap<Uuid, bool>,
    not_working: BTreeSet<(Uuid, String)>,
    dependencies: BTreeMap<(Uuid, String), String>,
    roles: BTreeMap<String, Holding>,
    settings: Option<i64>,
}

fn rows(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn not_working(link: &Value) -> Option<&str> {
    let works = matches!(link["condition"].as_str()?, "answering" | "unknown");
    (!works).then(|| link["link"].as_str()).flatten()
}

fn dependency(row: &Value) -> Option<(String, String)> {
    let name = row["dependency"].as_str()?;
    let condition = row["condition"].as_str()?;
    let scope = row["scope"].as_str().unwrap_or_default();
    let name = if scope.is_empty() {
        name.to_owned()
    } else {
        format!("{name}:{scope}")
    };
    Some((name, condition.to_owned()))
}

fn move_key<K: Ord, V: Clone>(from: &BTreeMap<K, V>, to: &mut BTreeMap<K, V>, key: K) {
    match from.get(&key).cloned() {
        Some(value) => to.insert(key, value),
        None => to.remove(&key),
    };
}

fn changed<K: Ord + Clone, V: PartialEq>(
    before: &BTreeMap<K, V>,
    after: &BTreeMap<K, V>,
) -> BTreeSet<K> {
    before
        .keys()
        .chain(after.keys())
        .filter(|key| before.get(*key) != after.get(*key))
        .cloned()
        .collect()
}

impl Facts {
    pub fn of(state: &MikeState) -> Self {
        let mut facts = Self::default();
        for machine in &state.machines {
            let uuid = machine.machine_uuid;
            facts.up.insert(uuid, machine.up);
            facts.not_working.extend(
                rows(&machine.links)
                    .filter_map(not_working)
                    .map(|link| (uuid, link.to_owned())),
            );
            facts.dependencies.extend(
                rows(&machine.dependencies)
                    .filter_map(dependency)
                    .map(|(name, condition)| ((uuid, name), condition)),
            );
            facts.settings = facts.settings.max(machine.settings_version);
        }
        facts.roles = state
            .roles
            .iter()
            .map(|role| {
                (
                    role.role.clone(),
                    (role.holder_machine, role.status.clone()),
                )
            })
            .collect();
        facts
    }

    pub fn changes(&self, after: &Facts) -> Vec<Signal> {
        let mut found = BTreeSet::new();
        for machine in changed(&self.up, &after.up) {
            found.insert(Signal::new(Topic::Machine, Some(machine), ""));
        }
        for (machine, link) in self.not_working.symmetric_difference(&after.not_working) {
            found.insert(Signal::new(Topic::Link, Some(*machine), link));
        }
        for (machine, name) in changed(&self.dependencies, &after.dependencies) {
            found.insert(Signal::new(Topic::Dependency, Some(machine), &name));
        }
        for role in changed(&self.roles, &after.roles) {
            found.extend(self.role_signals(after, &role));
        }
        if self.settings != after.settings {
            found.insert(Signal::new(Topic::Settings, None, ""));
        }
        found.into_iter().collect()
    }

    fn role_signals(&self, after: &Facts, role: &str) -> Vec<Signal> {
        let holder = |facts: &Facts| facts.roles.get(role).and_then(|held| held.0);
        let holders: BTreeSet<Uuid> = [holder(self), holder(after)]
            .into_iter()
            .flatten()
            .collect();
        if holders.is_empty() {
            return vec![Signal::new(Topic::Role, None, role)];
        }
        holders
            .into_iter()
            .map(|machine| Signal::new(Topic::Role, Some(machine), role))
            .collect()
    }

    pub fn take(&mut self, after: &Facts, signal: &Signal) {
        match (signal.topic, signal.machine) {
            (Topic::Machine, Some(machine)) => move_key(&after.up, &mut self.up, machine),
            (Topic::Link, Some(machine)) => {
                let link = (machine, signal.name.clone());
                if after.not_working.contains(&link) {
                    self.not_working.insert(link);
                } else {
                    self.not_working.remove(&link);
                }
            }
            (Topic::Dependency, Some(machine)) => move_key(
                &after.dependencies,
                &mut self.dependencies,
                (machine, signal.name.clone()),
            ),
            (Topic::Role, _) => move_key(&after.roles, &mut self.roles, signal.name.clone()),
            (Topic::Settings, _) => self.settings = after.settings,
            _ => {}
        }
    }

    pub fn roles_held(&self, machine: Uuid) -> BTreeSet<String> {
        self.roles
            .iter()
            .filter(|(_, (holder, _))| *holder == Some(machine))
            .map(|(role, _)| role.clone())
            .collect()
    }

    pub fn role_names(&self) -> BTreeSet<String> {
        self.roles.keys().cloned().collect()
    }

    pub fn machines_up(&self) -> BTreeSet<Uuid> {
        self.up
            .iter()
            .filter(|(_, up)| **up)
            .map(|(machine, _)| *machine)
            .collect()
    }
}

pub fn changes(before: &MikeState, after: &MikeState) -> Vec<Signal> {
    if before.read_at.is_none() || after.read_at.is_none() {
        return Vec::new();
    }
    Facts::of(before).changes(&Facts::of(after))
}

#[cfg(test)]
#[path = "signals_tests.rs"]
mod tests;
