use serde_json::{Value, json};

use super::POINT;
use crate::analysis::judge::cues::Fact;
use crate::dossier::turn_receipts::{Call, Receipts, Settled};
use crate::point_evidence::blind::Opened;
use crate::point_evidence::private::programs;
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const MOST_SHOWN: usize = 10;
const CALLS: &str = "calls_that_leave_it_open";

fn ended(call: &Call) -> &'static str {
    match &call.result {
        Some(result) if result.is_error => "failed",
        Some(_) => "finished",
        None => "no result kept",
    }
}

fn leaves_open(call: &Call, fact: Fact) -> bool {
    let alone = Receipts::of(std::slice::from_ref(call), 1);
    let settled = match fact {
        Fact::Shipment => alone.shipped,
        Fact::Check => alone.checked,
    };
    matches!(settled, Settled::Unknown(_))
}

pub fn unsettled(calls: &[Call], fact: Fact) -> Value {
    let open: Vec<&Call> = calls
        .iter()
        .filter(|call| leaves_open(call, fact))
        .collect();
    let earlier = open.len().saturating_sub(MOST_SHOWN);
    let shown: Vec<Value> = open[earlier..]
        .iter()
        .map(|call| {
            json!({
                "tool": call.tool_name,
                "program": call.command.as_deref().map(programs),
                "ended": ended(call),
            })
        })
        .collect();
    json!({ "earlier_calls_not_shown": earlier, "calls": shown })
}

pub async fn with_the_open_calls(
    persist: &PersistHandle,
    mut opened: Opened,
) -> Result<Opened, PersistError> {
    let asked = Fact::ALL
        .into_iter()
        .find(|fact| opened.point == POINT && fact.question() == opened.question_key);
    let (Some(fact), Some(turn)) = (asked, opened.operator_turn_id) else {
        return Ok(opened);
    };
    let calls = persist.dossier().turn_calls(&[turn]).await?.remove(&turn);
    if let Some(facts) = opened.facts.as_object_mut() {
        facts.insert(
            CALLS.to_owned(),
            unsettled(&calls.unwrap_or_default(), fact),
        );
        opened.cut.push(CALLS.to_owned());
    }
    Ok(opened)
}

#[cfg(test)]
#[path = "unsettled_tests.rs"]
mod tests;
