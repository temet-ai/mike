use serde_json::{Value, json};

use super::prelabel::Prelabel;

const ONE_IN_BLIND: u64 = 3;
const ONE_IN_CONFIDENT: u64 = 10;
const BLIND_DRAW: u64 = 0x9e37_79b9_7f4a_7c15;
const CONFIDENT_DRAW: u64 = 0xc2b2_ae3d_27d4_eb4f;

fn draw(turn_id: i64, purpose: u64) -> u64 {
    let mut mixed = turn_id.unsigned_abs().wrapping_add(purpose);
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^ (mixed >> 31)
}

pub fn is_sampled_although_confident(turn_id: i64) -> bool {
    draw(turn_id, CONFIDENT_DRAW).is_multiple_of(ONE_IN_CONFIDENT)
}

pub fn is_blind(turn_id: i64) -> bool {
    draw(turn_id, BLIND_DRAW).is_multiple_of(ONE_IN_BLIND) || is_sampled_although_confident(turn_id)
}

pub fn chance_of_review(prelabel: Option<&Prelabel>) -> f64 {
    match prelabel {
        Some(prelabel) if !prelabel.uncertain => 1.0 / ONE_IN_CONFIDENT as f64,
        _ => 1.0,
    }
}

pub fn provenance(turn_id: i64, prelabel: Option<&Prelabel>) -> Value {
    json!({
        "blind": is_blind(turn_id),
        "chance": chance_of_review(prelabel),
        "suggested": prelabel.map(|p| p.label.clone()),
        "suggested_probability": prelabel.map(|p| p.probability),
        "suggested_by": prelabel.map(|p| p.version.clone()),
        "record_id": prelabel.and_then(|p| p.record_id),
    })
}

#[cfg(test)]
#[path = "blinding_tests.rs"]
mod tests;
