use serde::{Deserialize, Serialize};
use sqlx::types::Json;

use super::compare::Costs;
use super::cutoffs::Cutoffs;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct Policy {
    pub protected: Option<Vec<String>>,
    pub critical: Vec<String>,
    pub never_wrongly: Vec<String>,
    pub error_costs: Json<Costs>,
    pub cutoffs: Option<Json<Cutoffs>>,
    pub whole_call: bool,
    pub min_test_groups: i32,
    pub min_class_examples: i32,
    pub min_confidence: Option<f64>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            protected: None,
            critical: Vec::new(),
            never_wrongly: Vec::new(),
            error_costs: Json(Costs::new()),
            cutoffs: None,
            whole_call: false,
            min_test_groups: 30,
            min_class_examples: 5,
            min_confidence: None,
        }
    }
}

impl Policy {
    pub fn is_forbidden(&self, right: &str, given: &str) -> bool {
        right != given
            && (self.critical.iter().any(|one| one == right)
                || self.never_wrongly.iter().any(|one| one == given))
    }

    pub fn proving_cases(&self) -> usize {
        self.class_examples().div_ceil(2)
    }

    pub fn names_as_protected(&self, answer: &str) -> bool {
        let protected = self.protected.iter().flatten();
        protected.chain(&self.critical).any(|one| one == answer)
    }

    pub fn test_groups(&self) -> usize {
        usize::try_from(self.min_test_groups).unwrap_or(usize::MAX)
    }

    pub fn class_examples(&self) -> usize {
        usize::try_from(self.min_class_examples).unwrap_or(usize::MAX)
    }
}
