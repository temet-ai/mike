use std::collections::HashMap;

use anyhow::Result;
use chrono::{DateTime, Utc};

use super::point::{Judged, Prepared, ReplayPoint};
use crate::analysis::judge::jev::questions::{
    ABANDONED, ACCEPTED, ASKS_OPERATOR, CORRECTION_SIGNALS, DELIVERED, LEFT_OPEN, REDIRECTED,
    SHIPPED,
};
use crate::analysis::judge::jev::{
    self, Composed, POINT, QUESTION_SET, Shape, TurnFacts, UNCERTAIN_BELOW,
};
use crate::judge_worker::v2_judge::asker_of;
use crate::llm::decisions::point::Asked;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::decisions_replay::TurnJudgeItem;
use crate::store::persistence::eval_repo::EvalPersist as _;
use crate::store::persistence::turn_verdicts::JudgeTurnContextRow;
use crate::store::persistence::web_repo::WebPersist as _;
use crate::wire::genuine::PromptAuthor;

const CONTEXT_BATCH: usize = 500;
const NOT_APPLICABLE: &str = "not_applicable";

pub(super) struct Ready {
    pub item: TurnJudgeItem,
    pub context: JudgeTurnContextRow,
}

pub(super) struct TurnJudge;

pub(super) async fn load(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    limit: i64,
) -> Result<(Vec<Ready>, usize)> {
    let items = persist.web().replay_turn_judge_items(since, limit).await?;
    let mut contexts: HashMap<i64, JudgeTurnContextRow> = HashMap::new();
    for chunk in items.chunks(CONTEXT_BATCH) {
        let ids: Vec<i64> = chunk.iter().map(|i| i.turn_id).collect();
        for row in persist.eval().fetch_judge_turn_contexts(&ids).await? {
            contexts.insert(row.turn_id, row);
        }
    }
    let total = items.len();
    let ready: Vec<Ready> = items
        .into_iter()
        .filter_map(|item| {
            scorable_axes(&item)?;
            let context = contexts.remove(&item.turn_id)?;
            asked_by_a_person(&context).then_some(Ready { item, context })
        })
        .collect();
    let skipped = total - ready.len();
    Ok((ready, skipped))
}

pub(super) fn asked_by_a_person(context: &JudgeTurnContextRow) -> bool {
    asker_of(&context.prompt_kind) == PromptAuthor::Person
}

pub(super) fn facts(context: &JudgeTurnContextRow) -> TurnFacts<'_> {
    TurnFacts {
        turn_id: context.turn_id,
        session_id: Some(context.session_id),
        asker: PromptAuthor::Person,
        request: &context.user_prompt,
        assistant_text: &context.final_assistant_text,
        tool_call_count: context.tool_call_count,
        tool_error_count: context.tool_error_count,
        next_message: context.next_genuine_text.as_deref(),
    }
}

pub(super) fn shape(context: &JudgeTurnContextRow) -> Shape {
    jev::effective_shape(
        &facts(context),
        Shape::TwoAxis {
            has_next: context.next_genuine_text.is_some(),
        },
    )
}

fn axis_positive(question: &str, reaction: Option<&str>, delivery: Option<&str>) -> Option<bool> {
    match question {
        q if CORRECTION_SIGNALS.contains(&q) => reaction.map(|r| r == "corrected"),
        REDIRECTED => reaction.map(|r| r == "redirected"),
        ACCEPTED => reaction.map(|r| r == "accepted"),
        ABANDONED => delivery.map(|d| d == "none"),
        SHIPPED => delivery.map(|d| d == "shipped"),
        DELIVERED => delivery.map(|d| d == "shipped" || d == "delivered"),
        LEFT_OPEN => delivery.map(|d| d == "partial"),
        ASKS_OPERATOR => delivery.map(|d| d == "question"),
        _ => None,
    }
}

fn scorable_axes(item: &TurnJudgeItem) -> Option<(Option<&str>, Option<&str>)> {
    let reaction = item.gold_reaction.as_deref();
    let delivery = item
        .gold_delivery
        .as_deref()
        .filter(|label| *label != NOT_APPLICABLE);
    (reaction.is_some() || delivery.is_some()).then_some((reaction, delivery))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Agreement {
    pub reaction: Option<bool>,
    pub delivery: Option<bool>,
}

impl Agreement {
    pub(super) fn both(self) -> bool {
        self.reaction != Some(false) && self.delivery != Some(false)
    }
}

pub(super) fn agreement(item: &Ready, asked: &Asked) -> Option<Agreement> {
    gold_agreement(&item.item, &jev::compose(asked, shape(&item.context))?)
}

fn gold_agreement(item: &TurnJudgeItem, composed: &Composed) -> Option<Agreement> {
    let (reaction, delivery) = scorable_axes(item)?;
    Some(Agreement {
        reaction: reaction.map(|gold| gold == composed.reaction.code()),
        delivery: delivery.map(|gold| gold == composed.delivery.code()),
    })
}

fn gold_label(item: &TurnJudgeItem) -> String {
    let (reaction, delivery) = scorable_axes(item).unwrap_or((None, None));
    format!(
        "reaction={} delivery={}",
        reaction.unwrap_or("-"),
        delivery.unwrap_or("-")
    )
}

fn agrees_with_current(item: &TurnJudgeItem, composed: &Composed) -> Option<bool> {
    match (
        item.live_reaction.as_deref(),
        item.live_delivery.as_deref(),
        item.live_legacy_label.as_deref(),
    ) {
        (Some(reaction), Some(delivery), _) => {
            Some(composed.reaction.code() == reaction && composed.delivery.code() == delivery)
        }
        (_, _, Some(label)) => Some(composed.label.outcome_code() == label),
        _ => None,
    }
}

impl ReplayPoint for TurnJudge {
    type Item = Ready;
    const POINT: &'static str = POINT;
    const QUESTION_SET: &'static str = QUESTION_SET;
    const OUTCOME_SOURCE: &'static str = "operator_gold_axes";

    fn item_id(item: &Ready) -> String {
        item.item.turn_id.to_string()
    }

    fn item_at(item: &Ready) -> DateTime<Utc> {
        item.item.closed_at
    }

    fn label(item: &Ready) -> String {
        gold_label(&item.item)
    }

    fn prepare(item: &Ready) -> Prepared {
        let shape = shape(&item.context);
        let with_next = matches!(shape, Shape::TwoAxis { has_next: true });
        Prepared {
            state: jev::state::state(&facts(&item.context), with_next),
            questions: jev::questions::questions(shape),
        }
    }

    fn compose(item: &Ready, asked: &Asked) -> Option<Judged> {
        let composed = jev::compose(asked, shape(&item.context))?;
        let right = gold_agreement(&item.item, &composed)?.both();
        Some(Judged {
            composed: composed.json(UNCERTAIN_BELOW as f32),
            score: composed.confidence,
            positive: Some(right),
            decision_right: Some(right),
            agrees_current: agrees_with_current(&item.item, &composed),
        })
    }

    fn question_positive(item: &Ready, question: &str) -> Option<bool> {
        axis_positive(
            question,
            item.item.gold_reaction.as_deref(),
            item.item.gold_delivery.as_deref(),
        )
    }

    fn current_positive(item: &Ready, question: &str) -> Option<bool> {
        axis_positive(
            question,
            item.item.live_reaction.as_deref(),
            item.item.live_delivery.as_deref(),
        )
    }
}
