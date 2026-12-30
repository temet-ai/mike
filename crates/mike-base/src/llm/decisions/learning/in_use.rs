use std::collections::{BTreeMap, HashMap};

use super::case::{Case, Cases};
use super::compare::{Comparison, GroupSum, USUAL_DOUBT, cost, interval};
use super::model::Model;
use super::policy::Policy;
use super::reading::Reader;
use super::run_store::{self, Applied, Asked, Cause, InForce};
use crate::store::persistence::{PersistError, PersistHandle};

const GROUPS_TO_CALL_IT_WORSE: usize = 10;
const COST_WITHOUT_A_COMPARISON: f64 = 0.5;

struct Proven<'a> {
    case: &'a Case,
    answer: &'a str,
}

fn outcomes(cases: &Cases) -> HashMap<&str, &Case> {
    cases
        .usable
        .iter()
        .filter(|case| !case.only_trains())
        .map(|case| (case.item_key.as_str(), case))
        .collect()
}

fn proven<'a>(applied: &'a [Applied], cases: &'a Cases) -> Vec<Proven<'a>> {
    let by_item = outcomes(cases);
    applied
        .iter()
        .filter_map(|applied| {
            Some(Proven {
                case: by_item.get(applied.item_key.as_str())?,
                answer: &applied.answer,
            })
        })
        .collect()
}

fn costs_more(proven: &[Proven<'_>], before_cost: f64, policy: &Policy) -> Option<String> {
    let mut groups: BTreeMap<usize, GroupSum> = BTreeMap::new();
    for one in proven {
        let group = groups.entry(one.case.group).or_default();
        group.sum += cost(&policy.error_costs, &one.case.target, one.answer);
        group.cases += 1;
    }
    let groups: Vec<GroupSum> = groups.into_values().collect();
    if groups.len() < GROUPS_TO_CALL_IT_WORSE {
        return None;
    }
    let (low, high) = interval(&groups, USUAL_DOUBT, groups.len() as u64);
    (low > before_cost).then(|| {
        format!(
            "in use its mistakes cost {low:.2} to {high:.2} a case ({} groups); it may cost {before_cost:.2}",
            groups.len()
        )
    })
}

pub fn harm(
    applied: &[Applied],
    cases: &Cases,
    test: Option<&Comparison>,
    policy: &Policy,
) -> Option<String> {
    let before_cost = test
        .filter(|test| test.pairs > 0)
        .map_or(COST_WITHOUT_A_COMPARISON, |test| test.before_cost);
    costs_more(&proven(applied, cases), before_cost, policy)
}

fn as_the_caller_read_them(
    applied: Vec<Applied>,
    reader: Reader,
    model: &Model,
    cases: &Cases,
) -> Vec<Applied> {
    let by_item = outcomes(cases);
    applied
        .into_iter()
        .filter_map(|mut one| {
            let read_again = || reader.decided(model, by_item.get(one.item_key.as_str())?);
            one.answer = one.acted_on.clone().or_else(read_again)?;
            Some(one)
        })
        .collect()
}

pub async fn fault_in_use(
    persist: &PersistHandle,
    (asked, in_force): (&Asked, &InForce),
    (reader, policy): (Option<Reader>, &Policy),
    cases: &Cases,
) -> Result<Option<(Cause, String)>, PersistError> {
    let Some(model) = in_force
        .model
        .as_ref()
        .filter(|model| model.fault().is_none())
    else {
        let reason = "its stored model cannot be read".to_owned();
        return Ok(Some((Cause::Unreadable, reason)));
    };
    if in_force.corrupt_on > 0 {
        let reason = format!("{} machines found it corrupt", in_force.corrupt_on);
        return Ok(Some((Cause::Unreadable, reason)));
    }
    let mut applied =
        run_store::applied(persist, asked, in_force.artifact_id, policy.whole_call).await?;
    if let Some(reader @ Reader::WholeCall(_)) = reader {
        applied = as_the_caller_read_them(applied, reader, model, cases);
    }
    let harm = harm(&applied, cases, in_force.test.as_ref(), policy);
    Ok(harm.map(|reason| (Cause::WorseInUse, reason)))
}
