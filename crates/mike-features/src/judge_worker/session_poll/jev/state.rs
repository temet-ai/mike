use serde_json::{Value, json};

use super::exchanges::Exchange;
use super::ledger::Ledger;

pub fn state(exchanges: &[Exchange], ledger: Option<&Ledger>) -> Value {
    json!({
        "exchanges": exchanges.iter().map(Exchange::facts).collect::<Vec<_>>(),
        "ledger": ledger.map(Ledger::facts),
    })
}
