use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::examples::Example;
use crate::llm::decisions::learning::{
    NewExample, SyncScope, Synced, digest_of, made_from, origin_there,
};
use crate::reminders::supply_floor::FLOOR;
use crate::reminders::supply_floor::questions::POINT;
use crate::store::persistence::{PersistError, PersistHandle};

pub const VARIANT: &str = "lesson_selection_v1";
pub const SOURCE: &str = "lesson_receipt";
pub const KEPT_BACK: &str = "lesson_kept_back";
pub const PAST_HOLD: &str = "lesson_past_hold";
const SOURCE_VERSION: i32 = 1;
pub(super) const APPLICABLE: &str = "applicable";

fn reader_said(example: &Example) -> Option<bool> {
    let is_about_the_work = example.asked_our_model()? >= FLOOR;
    let was_asked_more = example.inputs.situational;
    (!is_about_the_work || !was_asked_more).then_some(is_about_the_work)
}

fn source_of(example: &Example) -> Option<&'static str> {
    if example.is_a_reading() {
        return None;
    }
    Some(match (example.kept_back, example.only_trains) {
        (true, true) => PAST_HOLD,
        (true, false) => KEPT_BACK,
        (false, _) => SOURCE,
    })
}

fn item_key(example: &Example) -> String {
    if example.kept_back {
        format!("lesson_candidate:{}", -example.item_id)
    } else {
        format!("supplied_item:{}", example.item_id)
    }
}

fn rows_behind(example: &Example, features: &Value) -> Value {
    let lesson = example.lesson_row.clone().unwrap_or_else(
        || json!({ "kind": "lesson", "id": example.lesson_id.to_string(), "digest": null }),
    );
    let turns = example.turns.iter().map(|turn| origin_there("turn", turn));
    let digest = digest_of(features, &Value::Null);
    made_from(
        json!({ "digest": digest }),
        std::iter::once(lesson).chain(turns),
    )
}

pub fn rows_of(example: &Example) -> Vec<NewExample> {
    let Some(source) = source_of(example) else {
        return Vec::new();
    };
    let features = example.inputs.flat();
    let axes = [
        (APPLICABLE, example.said.applied),
        ("used", example.said.used),
    ];
    let known = axes
        .into_iter()
        .filter_map(|(axis, said)| Some((axis, said?)));
    known
        .map(|(axis, target)| NewExample {
            point: POINT.to_owned(),
            variant: VARIANT.to_owned(),
            axis: axis.to_owned(),
            item_key: item_key(example),
            group_key: format!("session:{}", example.family_id),
            session_id: Some(example.session_id),
            decided_at: example.supplied_at,
            available_at: example.available_at,
            features: features.clone(),
            target: target.to_string(),
            incumbent: (axis == APPLICABLE)
                .then(|| reader_said(example))
                .flatten()
                .map(|said| said.to_string()),
            ask: Some(rows_behind(example, &features)),
            writer: example.writer.clone(),
            source: source.to_owned(),
            source_version: SOURCE_VERSION,
            source_key: example.source_key.clone(),
        })
        .collect()
}

pub async fn sync_lesson_examples(
    persist: &PersistHandle,
    examples: &[Example],
) -> Result<Synced, PersistError> {
    let mut total = Synced::default();
    for source in [SOURCE, KEPT_BACK, PAST_HOLD] {
        let of_source = examples.iter().filter(|row| source_of(row) == Some(source));
        let rows: Vec<NewExample> = of_source.flat_map(rows_of).collect();
        let scope = SyncScope {
            point: POINT.to_owned(),
            source: source.to_owned(),
            source_version: SOURCE_VERSION,
            since: DateTime::<Utc>::UNIX_EPOCH,
        };
        let synced = crate::llm::decisions::store(persist)
            .sync_learning_examples(&scope, &rows)
            .await?;
        total = total.and(synced);
    }
    Ok(total)
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
