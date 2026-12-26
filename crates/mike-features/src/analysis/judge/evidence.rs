use std::collections::HashMap;

use super::input_v2::JudgeTurnContext;
use crate::analysis::exchange::Exchange;
use crate::dossier::turn_receipts::{Receipts, Settled};
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TurnEvidence {
    pub exchange: Option<Exchange>,
    pub receipts: Receipts,
}

pub static NOT_READ: TurnEvidence = TurnEvidence {
    exchange: None,
    receipts: Receipts {
        check: None,
        ships: Vec::new(),
        checked: Settled::Unknown(crate::dossier::turn_receipts::NOT_LOADED),
        shipped: Settled::Unknown(crate::dossier::turn_receipts::NOT_LOADED),
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wanted {
    pub turn_id: i64,
    pub message_id: Option<i64>,
    pub calls_made: usize,
}

impl Wanted {
    pub fn of(ctx: &JudgeTurnContext) -> Self {
        Self {
            turn_id: ctx.turn_id,
            message_id: ctx.next_genuine_request_id,
            calls_made: usize::try_from(ctx.tool_call_count).unwrap_or(0),
        }
    }
}

pub async fn load(
    persist: &PersistHandle,
    wanted: &[Wanted],
) -> Result<HashMap<i64, TurnEvidence>, PersistError> {
    let turns: Vec<i64> = wanted.iter().map(|turn| turn.turn_id).collect();
    let pairs: Vec<(i64, Option<i64>)> = wanted
        .iter()
        .map(|turn| (turn.turn_id, turn.message_id))
        .collect();
    let mut calls = persist.dossier().turn_calls(&turns).await?;
    let mut exchanges = persist.dossier().exchanges(&pairs).await?;
    Ok(wanted
        .iter()
        .map(|turn| {
            let made = calls.remove(&turn.turn_id).unwrap_or_default();
            let evidence = TurnEvidence {
                exchange: exchanges.remove(&turn.turn_id),
                receipts: Receipts::of(&made, turn.calls_made),
            };
            (turn.turn_id, evidence)
        })
        .collect())
}

pub async fn load_one(persist: &PersistHandle, ctx: &JudgeTurnContext) -> TurnEvidence {
    found_for(persist, Wanted::of(ctx)).await
}

pub async fn receipts_of(persist: &PersistHandle, turn_id: i64, calls_made: i32) -> Receipts {
    let wanted = Wanted {
        turn_id,
        message_id: None,
        calls_made: usize::try_from(calls_made).unwrap_or(0),
    };
    found_for(persist, wanted).await.receipts
}

async fn found_for(persist: &PersistHandle, wanted: Wanted) -> TurnEvidence {
    match load(persist, &[wanted]).await {
        Ok(mut found) => found.remove(&wanted.turn_id).unwrap_or_default(),
        Err(error) => {
            tracing::warn!(turn_id = wanted.turn_id, %error, "turn judge: receipts and earlier messages not read");
            TurnEvidence::default()
        }
    }
}
