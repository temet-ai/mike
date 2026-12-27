use std::collections::{BTreeMap, HashMap};

use super::case::Cases;
use super::run_store::Asked;
use crate::store::persistence::{PersistError, PersistHandle};

pub const TRAINS_SEPARATELY: &str = "lesson_selection_v1";
pub(super) const WHY: &str = "the lesson selector trains separately";
const NOT_LISTED: &str = "not in the comparison scope";

pub type Ineligible = BTreeMap<String, BTreeMap<String, usize>>;
type Scope = HashMap<i64, Option<String>>;

impl Asked {
    pub fn trains_separately(&self) -> bool {
        self.variant == TRAINS_SEPARATELY
    }
}

pub(super) fn may_be_put_in_force(
    asked: &Asked,
    artifact_id: Option<i64>,
) -> Result<(), PersistError> {
    if artifact_id.is_some() && asked.trains_separately() {
        return Err(PersistError::DataInvariant(format!(
            "this model is only a comparison and cannot be put in force: {WHY}"
        )));
    }
    Ok(())
}

fn scope_of(rows: Vec<(i64, Option<String>)>) -> Scope {
    let mut scope = Scope::with_capacity(rows.len());
    for (id, reason) in rows {
        let known = scope.entry(id).or_default();
        *known = known.take().or(reason);
    }
    scope
}

fn keep_only(cases: &mut Cases, scope: &Scope) {
    let mut ineligible = Ineligible::new();
    cases.usable.retain(|case| {
        let reason = match scope.get(&case.id) {
            Some(None) => return true,
            Some(Some(reason)) => reason.as_str(),
            None => NOT_LISTED,
        };
        let of_reason = ineligible.entry(reason.to_owned()).or_default();
        *of_reason.entry(case.target.clone()).or_default() += 1;
        false
    });
    cases.ineligible = ineligible;
}

pub(super) async fn keep_eligible(
    persist: &PersistHandle,
    asked: &Asked,
    cases: &mut Cases,
) -> Result<(), PersistError> {
    if !asked.trains_separately() {
        return Ok(());
    }
    let ids: Vec<i64> = cases.usable.iter().map(|case| case.id).collect();
    let rows: Vec<(i64, Option<String>)> =
        crate::metrics::time_db("learning_comparison_scope", async {
            Ok::<_, PersistError>(
                sqlx::query_as(
                    "SELECT id, reason FROM decisions.lesson_comparison_scope WHERE id = ANY($1)",
                )
                .bind(&ids)
                .fetch_all(persist.pool())
                .await?,
            )
        })
        .await?;
    keep_only(cases, &scope_of(rows));
    tracing::info!(
        axis = asked.axis,
        eligible = cases.usable.len(),
        ineligible = ?cases.ineligible,
        "learning: chose the examples a comparison may use"
    );
    Ok(())
}

#[cfg(test)]
#[path = "only_compared_tests.rs"]
mod tests;
