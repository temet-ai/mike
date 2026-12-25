use serde_json::{Value, json};

use crate::recall_injector::scan_recall_tags;
use crate::store::persistence::supplied_items::{PendingVerdict, SavedJudgment, TopicRecall};

const DECIDED_BY: &str = "recall_tag";
const POINTER: &str = "The memory is one line that names a topic and the first sentence of a stored \
                       lesson. A session can use the line without fetching the rest.";

fn tagged_replies(item: &PendingVerdict, recall: &TopicRecall) -> Vec<bool> {
    let supplied_turn = item.final_reply.as_deref().unwrap_or_default();
    let machine_turns = item.span.iter().map(|turn| turn.final_reply.as_str());
    std::iter::once(supplied_turn)
        .chain(machine_turns)
        .map(|reply| scan_recall_tags(reply).contains(&recall.topic))
        .collect()
}

fn tag_in_reply(item: &PendingVerdict, recall: &TopicRecall) -> bool {
    tagged_replies(item, recall).contains(&true)
}

fn delivered(item: &PendingVerdict, recall: &TopicRecall) -> Option<bool> {
    if recall.came {
        return Some(true);
    }
    let replies = tagged_replies(item, recall);
    let asked_before_the_last_turn = replies
        .split_last()
        .is_some_and(|(_, earlier)| earlier.contains(&true));
    (recall.followed || asked_before_the_last_turn).then_some(false)
}

pub(super) fn judgment(item: &PendingVerdict) -> Option<SavedJudgment> {
    let recall = item.topic.as_ref()?;
    let tagged = tag_in_reply(item, recall);
    if !tagged && !recall.came {
        return None;
    }
    let asked = if tagged {
        "The final reply asks for this topic with a recall tag"
    } else {
        "The final reply asks for this topic by a name close to it"
    };
    let came = match delivered(item, recall) {
        Some(true) => "its lessons were in the next turn",
        Some(false) => "its lessons were not in the next turn",
        None => "there was no next turn to put its lessons in",
    };
    Some(SavedJudgment {
        verdict: "used".to_owned(),
        rationale: format!("{asked}, and {came}."),
        evidence: if tagged {
            format!("<mem:recall topic=\"{}\"/>", recall.topic)
        } else {
            String::new()
        },
        model: DECIDED_BY.to_owned(),
        question_set: None,
    })
}

pub fn facts(item: &PendingVerdict) -> Option<Value> {
    item.topic.as_ref().map(|recall| {
        json!({
            "note": POINTER,
            "recall_tag_in_final_reply": tag_in_reply(item, recall),
            "recall_block_in_next_turn": delivered(item, recall),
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
        let block = match delivered(item, recall) {
            Some(true) => "yes",
            Some(false) => "no",
            None => "there was no next turn",
        };
        format!("{POINTER}\nrecall tag in the final reply: {tag}\nrecall block in the next turn: {block}")
    })
}

#[cfg(test)]
#[path = "topic_use_tests.rs"]
mod tests;
