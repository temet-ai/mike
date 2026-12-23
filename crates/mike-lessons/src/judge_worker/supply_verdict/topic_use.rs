use serde_json::{Value, json};

use super::prompt::Answer;
use crate::recall_injector::scan_recall_tags;
use crate::store::persistence::supplied_items::{PendingVerdict, TopicRecall};

pub const JUDGED_BY: &str = "recall_tag";

fn tag_in_reply(item: &PendingVerdict, recall: &TopicRecall) -> bool {
    scan_recall_tags(item.final_reply.as_deref().unwrap_or_default())
        .iter()
        .any(|asked| *asked == recall.topic)
}

pub fn used_by_recall(item: &PendingVerdict) -> Option<Answer> {
    let recall = item.topic.as_ref()?;
    let tagged = tag_in_reply(item, recall);
    if !tagged && recall.delivered != Some(true) {
        return None;
    }
    let asked = if tagged {
        "The final reply asks for this topic with a recall tag"
    } else {
        "The final reply asks for this topic by a name close to it"
    };
    let came = match recall.delivered {
        Some(true) => "its lessons were in the next turn",
        Some(false) => "its lessons were not in the next turn",
        None => "there was no next turn to put its lessons in",
    };
    Some(Answer {
        verdict: "used".to_owned(),
        rationale: format!("{asked}, and {came}."),
        evidence: if tagged {
            format!("<mem:recall topic=\"{}\"/>", recall.topic)
        } else {
            String::new()
        },
    })
}

pub fn facts(item: &PendingVerdict) -> Option<Value> {
    item.topic.as_ref().map(|recall| {
        json!({
            "recall_tag_in_final_reply": tag_in_reply(item, recall),
            "recall_block_in_next_turn": recall.delivered,
        })
    })
}

pub fn facts_text(item: &PendingVerdict) -> Option<String> {
    item.topic.as_ref().map(|recall| {
        let tag = if tag_in_reply(item, recall) {
            "yes"
        } else {
            "no"
        };
        let block = match recall.delivered {
            Some(true) => "yes",
            Some(false) => "no",
            None => "there was no next turn",
        };
        format!("recall tag in the final reply: {tag}\nrecall block in the next turn: {block}")
    })
}

#[cfg(test)]
#[path = "topic_use_tests.rs"]
mod tests;
