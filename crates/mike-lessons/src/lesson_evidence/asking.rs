use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ItemTrace, LEARNING, SourceRef, Trace};

pub const FEATURES: &str = "lesson_features_v1";
pub const NOTHING_DONE: &str = "none";

pub type Features = Map<String, Value>;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Item {
    pub question_key: String,
    pub item_key: String,
    pub revision: Option<String>,
    pub group_key: Option<String>,
    pub features: Features,
}

impl Item {
    pub fn new(question_key: impl Into<String>, item_key: impl Into<String>) -> Self {
        Self {
            question_key: question_key.into(),
            item_key: item_key.into(),
            ..Self::default()
        }
    }

    pub fn revision(mut self, revision: impl ToString) -> Self {
        self.revision = Some(revision.to_string());
        self
    }

    pub fn group(mut self, group_key: impl Into<String>) -> Self {
        self.group_key = Some(group_key.into());
        self
    }

    pub fn features(mut self, features: Features) -> Self {
        self.features = features;
        self
    }
}

pub fn lesson_source(id: i64, revision: Option<i32>) -> SourceRef {
    SourceRef {
        kind: "lesson",
        id: id.to_string(),
        revision: revision.map(|r| r.to_string()),
        happened_at: None,
        available_at: None,
    }
}

pub fn with_features(mut state: Value, items: &[Item]) -> Value {
    let learning: Map<String, Value> = items
        .iter()
        .filter(|item| !item.features.is_empty())
        .map(|item| {
            (
                item.question_key.clone(),
                Value::Object(item.features.clone()),
            )
        })
        .collect();
    if let Some(facts) = state.as_object_mut()
        && !learning.is_empty()
    {
        facts.insert(LEARNING.to_owned(), Value::Object(learning));
    }
    state
}

pub fn about(
    mut subject: DecisionSubject,
    subject_key: Option<String>,
    items: &[Item],
    sources: Vec<SourceRef>,
) -> DecisionSubject {
    let traced: BTreeMap<String, ItemTrace> = items
        .iter()
        .map(|item| {
            let trace = ItemTrace {
                revision: item.revision.clone(),
                group_key: item.group_key.clone(),
                ..ItemTrace::of(item.item_key.clone())
            };
            (item.question_key.clone(), trace)
        })
        .collect();
    subject.trace = Trace {
        subject_key,
        items: traced,
        sources,
        feature_version: Some(FEATURES.to_owned()),
        ..subject.trace
    };
    subject
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn with_features_puts_each_items_numbers_under_its_question() {
        let one = Item::new("lesson_1", "lesson:1/rev:1")
            .features(Map::from_iter([("chars".to_owned(), json!(12.0))]));
        let none = Item::new("lesson_2", "lesson:2/rev:1");
        let state = with_features(json!({"lessons": []}), &[one, none]);
        assert_eq!(state[LEARNING], json!({"lesson_1": {"chars": 12.0}}));
        assert_eq!(with_features(json!({"a": 1}), &[]), json!({"a": 1}));
    }

    #[test]
    fn about_names_every_item_with_its_revision() {
        let item = Item::new("lesson_1", "lesson:1/rev:3").revision(3);
        let subject = about(DecisionSubject::default(), None, &[item], Vec::new());
        let traced = subject.trace.items.get("lesson_1");
        assert_eq!(
            traced.map(|t| (t.item_key.as_str(), t.revision.as_deref())),
            Some(("lesson:1/rev:3", Some("3")))
        );
    }
}
