use serde::{Deserialize, Serialize};
use sqlx::types::Json;

use super::compare::Costs;
use super::cutoffs::Cutoffs;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct Policy {
    pub min_gain: f64,
    pub protected: Option<Vec<String>>,
    pub critical: Vec<String>,
    pub never_wrongly: Vec<String>,
    pub error_costs: Json<Costs>,
    pub cutoffs: Option<Json<Cutoffs>>,
    pub whole_call: bool,
    pub min_test_groups: i32,
    pub min_class_examples: i32,
    pub min_confidence: Option<f64>,
    pub speed_margin: Option<f64>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            min_gain: 0.02,
            protected: None,
            critical: Vec::new(),
            never_wrongly: Vec::new(),
            error_costs: Json(Costs::new()),
            cutoffs: None,
            whole_call: false,
            min_test_groups: 30,
            min_class_examples: 20,
            min_confidence: None,
            speed_margin: None,
        }
    }
}

impl Policy {
    pub fn never_allowed(&self, right: &str, given: &str) -> Option<String> {
        if right == given {
            None
        } else if self.critical.iter().any(|one| one == right) {
            Some(format!(
                "it answered {given} where {right} was right, which it may never miss"
            ))
        } else if self.never_wrongly.iter().any(|one| one == given) {
            Some(format!(
                "it answered {given} where {right} was right, and {given} may never be wrong"
            ))
        } else {
            None
        }
    }

    pub fn needs_proof_on(&self) -> Vec<&str> {
        let named = self.critical.iter().chain(self.protected.iter().flatten());
        let mut named: Vec<&str> = named.map(String::as_str).collect();
        named.sort_unstable();
        named.dedup();
        named
    }

    pub fn proving_cases(&self) -> usize {
        self.class_examples().div_ceil(2)
    }

    pub fn names_as_protected(&self, answer: &str) -> bool {
        let protected = self.protected.iter().flatten();
        protected.chain(&self.critical).any(|one| one == answer)
    }

    pub fn may_lose(&self, answer: &str, cases: usize) -> f64 {
        match &self.protected {
            None => self.min_gain * cases as f64,
            Some(protected) if protected.iter().any(|one| one == answer) => 0.0,
            Some(_) => f64::INFINITY,
        }
    }

    pub fn test_groups(&self) -> usize {
        usize::try_from(self.min_test_groups).unwrap_or(usize::MAX)
    }

    pub fn class_examples(&self) -> usize {
        usize::try_from(self.min_class_examples).unwrap_or(usize::MAX)
    }
}
