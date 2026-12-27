use chrono::{DateTime, Duration, Utc};

use super::evidence::{Basis, Evidence, KeptBack, READ_BY_A_SESSION, Reading, ReceiptRow, Supply};
use crate::lesson_cache::SelectionInputs;

pub fn at(hours: i64) -> DateTime<Utc> {
    DateTime::<Utc>::UNIX_EPOCH + Duration::hours(24 * 365 + hours)
}

pub fn supply(item: i64, lesson: i64, session: i64, hours: i64) -> Supply {
    Supply {
        item_id: item,
        lesson_id: lesson,
        session_id: session,
        family_id: session,
        request_id: item,
        place_score: None,
        match_score: None,
        supplied_at: at(hours),
        chance: 1.0,
        kind: "correction".to_owned(),
        lesson: "Run `scripts/cx` for every build".to_owned(),
        prompt: Some("build it with scripts/cx".to_owned()),
        ..Supply::default()
    }
}

pub fn receipt(item: i64, verdict: &str, known: i64) -> ReceiptRow {
    ReceiptRow {
        item_id: item,
        revision: 1,
        applicable: Some(verdict != "not_applicable"),
        both_ways: true,
        verdict: (verdict != "applied").then(|| verdict.to_owned()),
        available_at: at(known),
        superseded_at: None,
        writer: "session".to_owned(),
        source: "lesson_action_v1".to_owned(),
        source_key: format!("tool:{item}"),
        reading: Reading::default(),
    }
}

pub fn kept_back(
    candidate: i64,
    lesson: i64,
    session: i64,
    (hours, applied): (i64, bool),
) -> KeptBack {
    KeptBack {
        candidate_id: candidate,
        lesson_id: lesson,
        session_id: session,
        family_id: session,
        request_id: candidate,
        decided_at: at(hours),
        applied: Some(applied),
        reading: Reading::default(),
        revision: 1,
        available_at: at(hours + 1),
        writer: "session".to_owned(),
        source: "lesson_moment_v2".to_owned(),
        source_key: format!("turn:{candidate}"),
        turns: vec![candidate],
        lesson_row: None,
        recorded: Some(SelectionInputs::default().flat()),
        asked_model: Some("local/small".to_owned()),
        asked_chance: Some(0.2),
    }
}

pub fn read_by_a_session(
    receipt: ReceiptRow,
    (about_the_work, asked_situation, comes_up): (bool, bool, Option<bool>),
) -> ReceiptRow {
    ReceiptRow {
        applicable: None,
        verdict: None,
        source: READ_BY_A_SESSION.to_owned(),
        source_key: format!("item:{}", -receipt.item_id),
        reading: Reading {
            about_the_work: Some(about_the_work),
            asked_situation: Some(asked_situation),
            comes_up,
        },
        ..receipt
    }
}

pub fn evidence(rows: &[(Supply, ReceiptRow)]) -> Evidence {
    Evidence {
        supplies: rows.iter().map(|(supply, _)| supply.clone()).collect(),
        receipts: rows.iter().map(|(_, receipt)| receipt.clone()).collect(),
        kept_back: Vec::new(),
        rewrites: Vec::new(),
        left_out: Vec::new(),
        basis: Basis::default(),
    }
}

pub fn dice(n: i64, salt: u64) -> f64 {
    let mut mixed = (n as u64 ^ salt.rotate_left(32)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (mixed ^ (mixed >> 31)) as f64 / u64::MAX as f64
}
