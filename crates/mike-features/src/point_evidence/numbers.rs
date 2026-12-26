use std::collections::BTreeMap;

use serde_json::{Map, Value};

pub type Numbers = Map<String, Value>;

pub const FIELD: &str = "_learning";

pub fn flag(value: bool) -> f64 {
    if value { 1.0 } else { 0.0 }
}

pub fn size(count: usize) -> f64 {
    let bounded = u32::try_from(count).unwrap_or(u32::MAX);
    f64::from(bounded).ln_1p()
}

pub fn with_numbers(mut state: Value, numbers: BTreeMap<String, Numbers>) -> Value {
    if let Value::Object(fields) = &mut state {
        let by_question = numbers
            .into_iter()
            .map(|(question, found)| (question, Value::Object(found)))
            .collect();
        fields.insert(FIELD.to_owned(), Value::Object(by_question));
    }
    state
}
