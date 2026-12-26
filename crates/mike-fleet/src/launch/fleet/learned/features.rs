use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use crate::launch::fleet::hunks::words;
use crate::llm::decisions::trace::LEARNING;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Features(BTreeMap<String, f64>);

impl Features {
    pub fn number(mut self, name: &str, value: f64) -> Self {
        if value.is_finite() {
            self.0.insert(name.to_owned(), value);
        }
        self
    }

    pub fn flag(self, name: &str, is_so: bool) -> Self {
        self.number(name, f64::from(u8::from(is_so)))
    }

    pub fn count(self, name: &str, count: usize) -> Self {
        self.number(name, (count as f64).ln_1p())
    }

    pub fn known(self, name: &str, value: Option<bool>) -> Self {
        match value {
            Some(is_so) => self.flag(name, is_so),
            None => self.flag(&format!("missing:{name}"), true),
        }
    }

    pub fn of_option(mut self, option: &str, features: Self) -> Self {
        for (name, value) in features.0 {
            self.0.insert(format!("opt/{option}/{name}"), value);
        }
        self
    }

    pub fn each_named(&self, name: impl Fn(&str) -> String) -> Self {
        Self(
            self.0
                .iter()
                .map(|(old, value)| (name(old), *value))
                .collect(),
        )
    }

    pub fn get(&self, name: &str) -> Option<f64> {
        self.0.get(name).copied()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn to_value(&self) -> Value {
        json!(self.0)
    }
}

pub fn learning(state: Value, by_question: BTreeMap<String, Features>) -> Value {
    let Value::Object(mut state) = state else {
        return state;
    };
    let known: Map<String, Value> = by_question
        .into_iter()
        .filter(|(_, features)| !features.is_empty())
        .map(|(key, features)| (key, features.to_value()))
        .collect();
    if !known.is_empty() {
        state.insert(LEARNING.to_owned(), Value::Object(known));
    }
    Value::Object(state)
}

pub fn text<'a>(state: &'a Value, key: &str) -> &'a str {
    state.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub fn items(state: &Value, key: &str) -> usize {
    state.get(key).and_then(Value::as_array).map_or(0, Vec::len)
}

pub fn all_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => items.iter().map(all_text).collect::<Vec<_>>().join("\n"),
        Value::Object(map) => map.values().map(all_text).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

pub fn share_named(of: &BTreeSet<String>, within: &str) -> f64 {
    if of.is_empty() {
        return 0.0;
    }
    let there = words(within);
    of.intersection(&there).count() as f64 / of.len() as f64
}

pub fn says_any(text: &str, marks: &[&str]) -> bool {
    let text = text.to_lowercase();
    marks.iter().any(|mark| text.contains(mark))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn features_stand_beside_the_facts_under_their_question() {
        let state = learning(
            json!({"task": "T1"}),
            BTreeMap::from([
                ("met".to_owned(), Features::default().flag("green", true)),
                ("none".to_owned(), Features::default()),
            ]),
        );
        assert_eq!(state["task"], "T1");
        assert_eq!(state[LEARNING], json!({"met": {"green": 1.0}}));
    }

    #[test]
    fn an_unknown_fact_is_marked_missing_and_never_a_no() {
        let features = Features::default()
            .known("green", None)
            .number("bad", f64::NAN);
        assert_eq!(features.to_value(), json!({"missing:green": 1.0}));
    }

    #[test]
    fn the_features_of_an_option_carry_its_key() {
        let one = Features::default().flag("names_a_file", true);
        let all = Features::default().of_option("c1", one);
        assert_eq!(all.get("opt/c1/names_a_file"), Some(1.0));
    }

    #[test]
    fn the_share_of_words_ignores_short_ones_and_case() {
        let of = words("the Parser reads a comma");
        assert!((share_named(&of, "PARSER and comma") - 2.0 / 3.0).abs() < 1e-9);
        assert!((share_named(&BTreeSet::new(), "x")).abs() < 1e-9);
    }
}
