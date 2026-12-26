use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

const ANY_OTHER: &str = "*";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Cutoffs(BTreeMap<String, f64>);

impl Cutoffs {
    pub fn none_needed() -> Self {
        Self::of(&[(ANY_OTHER, 0.0)])
    }

    pub fn of(least: &[(&str, f64)]) -> Self {
        let owned = |(answer, least): &(&str, f64)| ((*answer).to_owned(), *least);
        Self(least.iter().map(owned).collect())
    }

    pub fn lets_through(&self, answer: &str, chance: f64) -> bool {
        self.0
            .get(answer)
            .or_else(|| self.0.get(ANY_OTHER))
            .is_some_and(|least| chance > *least)
    }

    pub fn fault(&self) -> Option<&'static str> {
        let usable = |least: &f64| (0.0..1.0).contains(least);
        (!self.0.values().all(usable)).then_some("a cut-off is not between 0 and 1")
    }
}
