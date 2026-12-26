use std::collections::HashMap;

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde_json::json;

use super::jev::Source;
use super::point::{Judged, Prepared, ReplayPoint};
use crate::analysis::judge::evidence::{self, TurnEvidence, Wanted};
use crate::analysis::judge::input_v2::JudgeTurnContext;
use crate::analysis::judge::jev::questions::{FINDS_FAULT, SHIPPED, STOP_SET};
use crate::analysis::judge::jev::{
    self, Composed, POINT, QUESTION_SET, Shape, TurnFacts, UNCERTAIN_BELOW, state,
};
use crate::judge_worker::jev_turn::facts_of;
use crate::judge_worker::v2_judge::{asker_of, context_from_row};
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
    pub turn: ReadyTurn,
}

pub(super) struct ReadyTurn {
    pub context: JudgeTurnContext,
    pub evidence: TurnEvidence,
}

impl ReadyTurn {
    pub fn facts(&self) -> TurnFacts<'_> {
        facts_of(&self.context, &self.evidence)
    }

    pub fn shape(&self) -> Shape {
        Shape::TwoAxis {
            has_next: self.facts().next_prompt().is_some(),
        }
    }

    pub fn stop(&self) -> Prepared {
        let facts = self.facts();
        Prepared {
            state: state::stop_state(&facts, facts.receipts()),
            questions: jev::stop_questions(&facts, jev::open(&facts)),
        }
    }

    pub fn reply(&self) -> Prepared {
        let facts = self.facts();
        match facts.next_prompt() {
            Some(next) => Prepared {
                state: state::reply_state(&facts, &next),
                questions: jev::reply_questions(&next),
            },
            None => self.stop(),
        }
    }

    pub fn composed_stop(&self, asked: &Asked) -> Option<Composed> {
        let facts = self.facts();
        jev::compose(
            asked,
            Shape::TwoAxis { has_next: false },
            &jev::seen(&facts),
        )
    }
}

pub(super) struct TurnJudge;

pub(super) struct TurnJudgeStop;

pub(super) async fn ready_turns(
    persist: &PersistHandle,
    turn_ids: &[i64],
) -> Result<HashMap<i64, ReadyTurn>> {
    let mut ready = HashMap::new();
    for chunk in turn_ids.chunks(CONTEXT_BATCH) {
        let contexts: Vec<JudgeTurnContext> = persist
            .eval()
            .fetch_judge_turn_contexts(chunk)
            .await?
            .iter()
            .filter(|row| asked_by_a_person(row))
            .filter_map(context_from_row)
            .collect();
        let wanted: Vec<Wanted> = contexts.iter().map(Wanted::of).collect();
        let mut found = evidence::load(persist, &wanted).await?;
        ready.extend(contexts.into_iter().map(|context| {
            let evidence = found.remove(&context.turn_id).unwrap_or_default();
            (context.turn_id, ReadyTurn { context, evidence })
        }));
    }
    Ok(ready)
}

async fn load(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    limit: i64,
    scorable: fn(&TurnJudgeItem) -> bool,
) -> Result<(Vec<Ready>, usize)> {
    let items = persist.web().replay_turn_judge_items(since, limit).await?;
    let ids: Vec<i64> = items.iter().map(|item| item.turn_id).collect();
    let mut turns = ready_turns(persist, &ids).await?;
    let total = items.len();
    let ready: Vec<Ready> = items
        .into_iter()
        .filter(scorable)
        .filter_map(|item| {
            let turn = turns.remove(&item.turn_id)?;
            Some(Ready { item, turn })
        })
        .collect();
    let skipped = total - ready.len();
    Ok((ready, skipped))
}

pub(super) async fn load_replies(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    limit: i64,
) -> Result<(Vec<Ready>, usize)> {
    load(persist, since, limit, |item| item.gold_reaction.is_some()).await
}

pub(super) async fn load_stops(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    limit: i64,
) -> Result<(Vec<Ready>, usize)> {
    let (mut ready, skipped) =
        load(persist, since, limit, |item| gold_delivery(item).is_some()).await?;
    let found = ready.len();
    ready.retain(|item| item.turn.facts().closing.final_answer().is_some());
    let unanswered = found - ready.len();
    Ok((ready, skipped + unanswered))
}

fn asked_by_a_person(context: &JudgeTurnContextRow) -> bool {
    asker_of(&context.prompt_kind) == PromptAuthor::Person
}

fn gold_delivery(item: &TurnJudgeItem) -> Option<&str> {
    item.gold_delivery
        .as_deref()
        .filter(|label| *label != NOT_APPLICABLE)
}

fn axis_positive(question: &str, reaction: Option<&str>, delivery: Option<&str>) -> Option<bool> {
    match question {
        FINDS_FAULT => reaction.map(|r| r == "corrected"),
        SHIPPED => delivery.map(|d| d == "shipped"),
        _ => None,
    }
}

impl ReplayPoint for TurnJudge {
    type Item = Ready;
    const POINT: &'static str = POINT;
    const QUESTION_SET: &'static str = QUESTION_SET;
    const OUTCOME_SOURCE: &'static str = "review_label";

    fn source(item: &Ready) -> Source {
        Source::Session(item.item.session_id)
    }

    fn item_id(item: &Ready) -> String {
        item.item.turn_id.to_string()
    }

    fn item_at(item: &Ready) -> DateTime<Utc> {
        item.item.closed_at
    }

    fn label(item: &Ready) -> String {
        format!(
            "reaction={}",
            item.item.gold_reaction.as_deref().unwrap_or("-")
        )
    }

    fn prepare(item: &Ready) -> Prepared {
        item.turn.reply()
    }

    fn compose(item: &Ready, asked: &Asked) -> Option<Judged> {
        let gold = item.item.gold_reaction.as_deref()?;
        let reaction = match item.turn.shape() {
            Shape::TwoAxis { has_next: true } => jev::axes_answered(asked, false).0?,
            _ => item.turn.composed_stop(asked)?.reaction,
        };
        let right = gold == reaction.code();
        let live = item.item.live_reaction.as_deref();
        Some(Judged {
            composed: json!({ "reaction": reaction.code() }),
            score: asked.noul(FINDS_FAULT).unwrap_or_default(),
            positive: Some(right),
            decision_right: Some(right),
            agrees_current: live.map(|live| live == reaction.code()),
        })
    }

    fn question_positive(item: &Ready, question: &str) -> Option<bool> {
        axis_positive(question, item.item.gold_reaction.as_deref(), None)
    }

    fn current_positive(item: &Ready, question: &str) -> Option<bool> {
        axis_positive(question, item.item.live_reaction.as_deref(), None)
    }
}

impl ReplayPoint for TurnJudgeStop {
    type Item = Ready;
    const POINT: &'static str = POINT;
    const QUESTION_SET: &'static str = STOP_SET;
    const OUTCOME_SOURCE: &'static str = "review_label";

    fn source(item: &Ready) -> Source {
        Source::Session(item.item.session_id)
    }

    fn item_id(item: &Ready) -> String {
        item.item.turn_id.to_string()
    }

    fn item_at(item: &Ready) -> DateTime<Utc> {
        item.item.closed_at
    }

    fn label(item: &Ready) -> String {
        format!("delivery={}", gold_delivery(&item.item).unwrap_or("-"))
    }

    fn prepare(item: &Ready) -> Prepared {
        item.turn.stop()
    }

    fn compose(item: &Ready, asked: &Asked) -> Option<Judged> {
        let composed = item.turn.composed_stop(asked)?;
        let right = gold_delivery(&item.item)? == composed.delivery.code();
        let live = item.item.live_delivery.as_deref();
        Some(Judged {
            composed: composed.json(UNCERTAIN_BELOW as f32),
            score: composed.axes.delivery_confidence,
            positive: Some(right),
            decision_right: Some(right),
            agrees_current: live.map(|live| live == composed.delivery.code()),
        })
    }

    fn question_positive(item: &Ready, question: &str) -> Option<bool> {
        axis_positive(question, None, gold_delivery(&item.item))
    }

    fn current_positive(item: &Ready, question: &str) -> Option<bool> {
        axis_positive(question, None, item.item.live_delivery.as_deref())
    }
}
