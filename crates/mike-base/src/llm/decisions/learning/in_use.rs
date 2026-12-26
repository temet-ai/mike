use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::case::{Case, Cases};
use super::compare::{
    ClassFigures, Comparison, GroupSum, USUAL_DOUBT, chance_of_at_least, cost, interval,
};
use super::model::Model;
use super::policy::Policy;
use super::reading::Reader;
use super::run_store::{self, Applied, Asked, Cause, InForce};
use crate::store::persistence::{PersistError, PersistHandle};

const GROUPS_TO_CALL_IT_WORSE: usize = 10;

struct Proven<'a> {
    case: &'a Case,
    answer: &'a str,
}

fn proven<'a>(applied: &'a [Applied], cases: &'a Cases) -> Vec<Proven<'a>> {
    let by_item: HashMap<&str, &Case> = cases
        .usable
        .iter()
        .map(|case| (case.item_key.as_str(), case))
        .collect();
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

fn made_a_mistake_it_may_never_make(proven: &[Proven<'_>], policy: &Policy) -> Option<String> {
    proven
        .iter()
        .find_map(|one| policy.never_allowed(&one.case.target, one.answer))
}

fn usually_missed(before: &ClassFigures) -> f64 {
    before.cases.saturating_sub(before.before_right) as f64 / before.cases.max(1) as f64
}

fn missed_what_is_protected(
    proven: &[Proven<'_>],
    test: &Comparison,
    policy: &Policy,
) -> Option<String> {
    let mut groups: BTreeMap<&str, (BTreeSet<usize>, BTreeSet<usize>)> = BTreeMap::new();
    for one in proven {
        let kind = one.case.answer_kind();
        if !policy.names_as_protected(kind) {
            continue;
        }
        let (all, wrong) = groups.entry(kind).or_default();
        all.insert(one.case.group);
        if one.answer != one.case.target {
            wrong.insert(one.case.group);
        }
    }
    groups.into_iter().find_map(|(kind, (all, wrong))| {
        let usual = usually_missed(test.by_answer.get(kind)?);
        let luck = chance_of_at_least(wrong.len(), all.len(), usual);
        (luck < USUAL_DOUBT).then(|| {
            format!(
                "in use it was wrong in {} of {} groups where {kind} was right; what it replaced was wrong in {:.0} of 100",
                wrong.len(),
                all.len(),
                usual * 100.0
            )
        })
    })
}

fn costs_more(proven: &[Proven<'_>], test: &Comparison, policy: &Policy) -> Option<String> {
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
    (low > test.before_cost).then(|| {
        format!(
            "in use its mistakes cost {low:.2} to {high:.2} a case ({} groups); those of what it replaced cost {:.2}",
            groups.len(),
            test.before_cost
        )
    })
}

pub fn harm(
    applied: &[Applied],
    cases: &Cases,
    test: Option<&Comparison>,
    policy: &Policy,
) -> Option<String> {
    let proven = proven(applied, cases);
    made_a_mistake_it_may_never_make(&proven, policy).or_else(|| {
        let test = test.filter(|test| test.pairs > 0)?;
        missed_what_is_protected(&proven, test, policy)
            .or_else(|| costs_more(&proven, test, policy))
    })
}

fn as_the_caller_read_them(
    applied: Vec<Applied>,
    reader: Reader,
    model: &Model,
    cases: &Cases,
) -> Vec<Applied> {
    let by_item: HashMap<&str, &Case> = cases
        .usable
        .iter()
        .map(|case| (case.item_key.as_str(), case))
        .collect();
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
