use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::text::{Given, by_digest};
use crate::store::persistence::PersistError;

pub const WRITERS: [&str; 4] = ["operator", "git", "session", "code"];
pub const MOST_FEATURES: usize = 4096;

pub fn axis_of(question_key: &str) -> String {
    let mut axis = String::with_capacity(question_key.len());
    let mut in_number = false;
    for letter in question_key.chars() {
        if !letter.is_ascii_digit() {
            axis.push(letter);
        } else if !in_number {
            axis.push('*');
        }
        in_number = letter.is_ascii_digit();
    }
    axis
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct NewExample {
    pub point: String,
    pub variant: String,
    pub axis: String,
    pub item_key: String,
    pub group_key: String,
    pub session_id: Option<i64>,
    pub decided_at: DateTime<Utc>,
    pub available_at: DateTime<Utc>,
    pub features: Value,
    pub target: String,
    pub incumbent: Option<String>,
    pub ask: Option<Value>,
    pub writer: String,
    pub source: String,
    pub source_version: i32,
    pub source_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ExampleKey {
    pub point: String,
    pub variant: String,
    pub axis: String,
    pub item_key: String,
    pub source: String,
    pub source_version: i32,
    pub source_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncScope {
    pub point: String,
    pub source: String,
    pub source_version: i32,
    pub since: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Synced {
    pub added: u64,
    pub revised: u64,
    pub withdrawn: u64,
    pub unchanged: u64,
    pub refused: u64,
}

impl Synced {
    pub fn written(&self) -> u64 {
        self.added + self.revised + self.withdrawn
    }

    pub fn and(self, other: Self) -> Self {
        Self {
            added: self.added + other.added,
            revised: self.revised + other.revised,
            withdrawn: self.withdrawn + other.withdrawn,
            unchanged: self.unchanged + other.unchanged,
            refused: self.refused + other.refused,
        }
    }
}

impl NewExample {
    pub fn without_its_text(self) -> Self {
        Self {
            ask: self.ask.map(by_digest),
            ..self
        }
    }

    pub fn key(&self) -> ExampleKey {
        ExampleKey {
            point: self.point.clone(),
            variant: self.variant.clone(),
            axis: self.axis.clone(),
            item_key: self.item_key.clone(),
            source: self.source.clone(),
            source_version: self.source_version,
            source_key: self.source_key.clone(),
        }
    }

    fn fault(&self) -> Option<String> {
        let named = [
            ("point", &self.point),
            ("variant", &self.variant),
            ("item_key", &self.item_key),
            ("group_key", &self.group_key),
            ("target", &self.target),
            ("source", &self.source),
            ("source_key", &self.source_key),
        ];
        if let Some((name, _)) = named.iter().find(|(_, value)| value.trim().is_empty()) {
            return Some(format!("{name} is empty"));
        }
        if self.axis.is_empty() || self.axis != axis_of(&self.axis) {
            return Some(format!(
                "the axis `{}` still holds a number: use learning::axis_of",
                self.axis
            ));
        }
        if self.source_version < 1 {
            return Some("source_version starts at 1".to_owned());
        }
        if !WRITERS.contains(&self.writer.as_str()) {
            return Some(format!("`{}` may not write a target", self.writer));
        }
        fault_of_features(&self.features, &self.target)
            .or_else(|| self.ask.as_ref().and_then(|ask| Given::read(ask).err()))
    }

    pub(super) fn as_stored(&self) -> Result<Value, PersistError> {
        let given = match &self.ask {
            Some(ask) => Given::read(ask).map_err(PersistError::DataInvariant)?,
            None => Given::none(),
        };
        let mut stored = serde_json::to_value(self)?;
        if let Some(stored) = stored.as_object_mut() {
            stored.remove("ask");
            stored.insert("origins".to_owned(), given.origins);
            stored.insert("ask_digest".to_owned(), given.digest.into());
            stored.insert("text".to_owned(), given.text.unwrap_or_default());
        }
        Ok(stored)
    }
}

fn fault_of_features(features: &Value, target: &str) -> Option<String> {
    let Some(named) = features.as_object() else {
        return Some("features is not an object".to_owned());
    };
    if named.len() > MOST_FEATURES {
        return Some(format!("more than {MOST_FEATURES} features"));
    }
    if let Some((name, _)) = named.iter().find(|(_, value)| !value.is_number()) {
        return Some(format!("the feature `{name}` is not a number"));
    }
    let options = options_in(named.keys());
    if !options.is_empty() && !options.contains(target) {
        return Some(format!("the target `{target}` is not among the options"));
    }
    named
        .keys()
        .find(|name| name.contains('/') && split_option(name).is_none())
        .map(|name| format!("the feature `{name}` is not `opt/<option>/<name>`"))
}

pub fn split_option(feature: &str) -> Option<(&str, &str)> {
    let (option, name) = feature.strip_prefix("opt/")?.rsplit_once('/')?;
    (!option.is_empty() && !name.is_empty()).then_some((option, name))
}

pub fn options_in<'a>(features: impl Iterator<Item = &'a String>) -> BTreeSet<&'a str> {
    features
        .filter_map(|name| split_option(name))
        .map(|(option, _)| option)
        .collect()
}

pub fn checked(examples: &[NewExample]) -> Result<(), PersistError> {
    let mut seen = BTreeSet::new();
    for example in examples {
        let fault = example
            .fault()
            .or_else(|| (!seen.insert(example.key())).then(|| "given twice".to_owned()));
        if let Some(fault) = fault {
            return Err(PersistError::DataInvariant(format!(
                "learning example {}/{}/{} of {}: {fault}",
                example.point, example.axis, example.item_key, example.source
            )));
        }
    }
    Ok(())
}
