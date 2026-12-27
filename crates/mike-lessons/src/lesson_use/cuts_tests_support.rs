use super::cuts::Scored;
use super::evidence::Said;
use super::examples::{Example, Place};

#[derive(Clone, Copy, PartialEq)]
pub enum Verdict {
    Used,
    Applied,
    NotApplicable,
    Ignored,
}

pub fn example(family: i64, verdict: Verdict, chance: f64) -> Example {
    let at = super::test_data::at(0);
    Example {
        item_id: family,
        lesson_id: 1,
        session_id: family,
        family_id: family,
        request_id: family,
        place: Place::default(),
        supplied_at: at,
        available_at: at,
        inputs: crate::lesson_cache::SelectionInputs::default(),
        turns: Vec::new(),
        lesson_row: None,
        rebuilt: false,
        said: Said {
            applied: Some(verdict != Verdict::NotApplicable),
            used: match verdict {
                Verdict::Used => Some(true),
                Verdict::Ignored => Some(false),
                Verdict::Applied | Verdict::NotApplicable => None,
            },
        },
        chance,
        kept_back: false,
        only_trains: false,
        kept_back_are_read: false,
        revision: 1,
        writer: "session".to_owned(),
        source: "lesson_action_v1".to_owned(),
        source_key: String::new(),
        asked_model: None,
        asked_chance: None,
    }
}

pub struct Row {
    pub example: Example,
    pub applicable: f64,
}

pub fn many(
    count: i64,
    verdict: Verdict,
    chance: f64,
    applicable: impl Fn(i64) -> f64,
) -> Vec<Row> {
    (0..count)
        .map(|n| Row {
            example: example(n + 1_000 * verdict as i64, verdict, chance),
            applicable: applicable(n),
        })
        .collect()
}

pub fn scored(rows: &[Row]) -> Vec<Scored<'_>> {
    rows.iter()
        .map(|row| Scored {
            example: &row.example,
            applicable: row.applicable,
            decided: true,
        })
        .collect()
}
