use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};
use uuid::Uuid;

use super::compose::{FLOOR, Supply, compose};
use super::decided::{self, Decided, Remembered};
use super::questions::{self, QUESTION_SET, key, situation_key};
use super::{Answers, Candidate, Context, in_time, state};
use crate::lesson_cache::DrawStage;
use crate::lesson_cache::assignment::Assignment;
use crate::lesson_cache::scores::chosen_choice;
use crate::lesson_situation::COMES_UP_AT;
use crate::llm::decisions::asked_for;
use crate::llm::decisions::deferred::Unrecorded;
use crate::llm::decisions::learning::features_of;
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ItemEffect, ItemTrace, LEARNING, Trace};
use crate::store::persistence::lesson_injections::draws::DrawRow;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

pub(super) const CONSUMER: &str = "lesson_supply";
pub(super) const FEATURES: &str = "lesson_selection_v1";
const NOTHING_APPLIED: &str = "none";
const FALLBACK: &str = "fallback";

pub(super) struct Asking<'a, 'b> {
    pub session_id: Option<i64>,
    pub context_id: i64,
    pub lessons: &'a [Candidate<'b>],
    pub no_room: &'a [i64],
}

pub(super) async fn ask(
    decider: &Decider,
    context: &Context<'_>,
    asking: &Asking<'_, '_>,
) -> Answers {
    let call = decider.ask_unrecorded(
        QUESTION_SET,
        asking.facts(context),
        questions::questions(asking.lessons),
        asking.subject(context),
        json!({ "floor": FLOOR, "comes_up_at": COMES_UP_AT }),
    );
    let Some((asked, pending)) = in_time::heard(call).await else {
        asking.remember(context, (Decided::NoAnswer, None), &asking.ids());
        return Answers::default();
    };
    asked_for::asked(decider.persist(), asked.attempt_id);
    match compose(&asked, asking.lessons) {
        Some(supply) if decider.applies() => {
            asking.answered(decider, context, asked, supply, pending)
        }
        other => {
            let score = other.map_or(0.0, |supply| supply.score);
            let (waiting, plain) = asking.without_an_answer(decider.applies());
            let effects = if decider.applies() {
                fallback_effects(&plain, &waiting)
            } else {
                Vec::new()
            };
            let composed = asked.composed(json!({ "score": score }));
            if pending.is_some() {
                record_later(pending, composed, NOTHING_APPLIED, effects);
            } else if !effects.is_empty() {
                decider
                    .mark_items(&asked, composed, NOTHING_APPLIED, &effects)
                    .await;
            }
            asking.remember(context, (Decided::NoAnswer, None), &waiting);
            let natural = asked.attempt_id.map(natural);
            asking.remember(context, (Decided::Sent, natural), &plain);
            Answers {
                kept: plain,
                ..Answers::default()
            }
        }
    }
}

pub(super) fn natural(attempt: Uuid) -> Assignment {
    Assignment {
        attempt,
        chance: 1.0,
    }
}

impl Asking<'_, '_> {
    pub(super) async fn wait_until_loaded(
        &self,
        decider: &Decider,
        context: &Context<'_>,
        limit: Duration,
    ) -> bool {
        let (facts, questions) = (self.facts(context), questions::questions(self.lessons));
        decider
            .wait_until_loaded(QUESTION_SET, (&facts, &questions), limit)
            .await
    }

    fn ids(&self) -> Vec<i64> {
        self.lessons.iter().map(|lesson| lesson.id).collect()
    }

    fn facts(&self, context: &Context<'_>) -> Value {
        let mut facts = state::state(context.text, &context.earlier, self.lessons);
        let mut seen: serde_json::Map<String, Value> = self
            .lessons
            .iter()
            .filter(|lesson| !lesson.topic_line)
            .filter_map(|lesson| {
                let inputs = chosen_choice(context.session, lesson.id)?.inputs?;
                Some((key(lesson.id), inputs.flat()))
            })
            .collect();
        if !seen.is_empty() {
            for lesson in self.lessons.iter().filter(|lesson| lesson.situational) {
                let question = situation_key(lesson.id);
                let inputs = features_of(&question, &facts);
                seen.insert(question, inputs);
            }
            facts[LEARNING] = Value::Object(seen);
        }
        facts
    }

    fn subject(&self, context: &Context<'_>) -> DecisionSubject {
        let subject_key = in_time::prompt_id().map(|id| format!("prompt:{id}"));
        let mut items = BTreeMap::new();
        for lesson in self.lessons {
            let known_as = subject_key
                .as_ref()
                .map_or_else(String::new, |of| format!("{of}/lesson:{}", lesson.id));
            let item = ItemTrace {
                revision: chosen_choice(context.session, lesson.id)
                    .and_then(|choice| choice.revision)
                    .map(|revision| revision.to_string()),
                ..ItemTrace::of(known_as)
            };
            if lesson.situational && item.revision.is_some() {
                items.insert(
                    situation_key(lesson.id),
                    ItemTrace {
                        revision: item.revision.clone(),
                        ..ItemTrace::default()
                    },
                );
            }
            items.insert(key(lesson.id), item);
        }
        DecisionSubject {
            session_id: self.session_id,
            trace: Trace {
                items,
                subject_key,
                feature_version: Some(FEATURES.to_owned()),
                ..Trace::default()
            },
            ..DecisionSubject::default()
        }
    }

    fn answered(
        &self,
        decider: &Decider,
        context: &Context<'_>,
        asked: Asked,
        mut supply: Supply,
        pending: Option<Unrecorded>,
    ) -> Answers {
        let share = context.let_through;
        let eligible = share.eligible(&supply, self.lessons);
        supply.let_through = share.picks((context.session, self.context_id), &supply, self.lessons);
        supply.let_through_chance = share.chance();
        supply.no_room = self.no_room.to_vec();
        let (drawn, held): (Vec<i64>, Vec<i64>) = supply
            .hold
            .iter()
            .partition(|id| supply.let_through.contains(id));
        let kept = asked.attempt_id.map(natural);
        let let_through = kept.map(|kept| Assignment {
            chance: share.chance(),
            ..kept
        });
        self.remember(context, (Decided::Sent, kept), &supply.keep);
        self.remember(context, (Decided::Sent, let_through), &drawn);
        self.remember(context, (Decided::Held, None), &held);
        self.remember(context, (Decided::NotYet, None), &supply.not_yet);
        self.remember(context, (Decided::NoAnswer, None), &supply.no_answer);
        self.keep_draws(
            decider,
            context,
            (asked.attempt_id, share.chance()),
            (&eligible, &drawn),
        );
        let effects = effects(&supply, &eligible);
        record_later(
            pending,
            asked.composed(supply.json()),
            supply.applied(),
            effects,
        );
        Answers {
            kept: supply.keep.iter().copied().chain(drawn).collect(),
            held,
            not_yet: supply.not_yet,
            no_room: Vec::new(),
        }
    }

    fn keep_draws(
        &self,
        decider: &Decider,
        context: &Context<'_>,
        (attempt, chance): (Option<Uuid>, f64),
        (eligible, drawn): (&[i64], &[i64]),
    ) {
        let (Some(attempt_id), Some(session_id)) = (attempt, self.session_id) else {
            return;
        };
        let rows: Vec<DrawRow> = eligible
            .iter()
            .map(|lesson_id| DrawRow {
                attempt_id,
                lesson_id: *lesson_id,
                session_id,
                lesson_revision: chosen_choice(context.session, *lesson_id)
                    .and_then(|choice| choice.revision),
                context_id: self.context_id,
                stage: DrawStage::Model.code(),
                chance,
                drawn: drawn.contains(lesson_id),
            })
            .collect();
        spawn_draws(decider, rows);
    }

    fn without_an_answer(&self, applies: bool) -> (Vec<i64>, Vec<i64>) {
        let (waiting, plain): (Vec<_>, Vec<_>) = self
            .lessons
            .iter()
            .partition(|lesson| lesson.situational || (applies && lesson.topic_line));
        let ids = |lessons: Vec<&Candidate<'_>>| lessons.iter().map(|l| l.id).collect();
        (ids(waiting), ids(plain))
    }

    pub(super) fn remember(
        &self,
        context: &Context<'_>,
        (decision, assignment): (Decided, Option<Assignment>),
        ids: &[i64],
    ) {
        let decisions = self
            .lessons
            .iter()
            .filter(|lesson| ids.contains(&lesson.id))
            .map(|lesson| Remembered {
                lesson_id: lesson.remembered_as(),
                decision,
                asked: state::asked_about(context, lesson),
                assignment,
                near: chosen_choice(context.session, lesson.id)
                    .and_then(|choice| choice.inputs?.prompt_match),
            });
        decided::remember(context.session, self.context_id, decisions);
    }
}

fn effects(supply: &Supply, eligible: &[i64]) -> Vec<ItemEffect> {
    let lists = [
        (&supply.keep, "sent"),
        (&supply.hold, "held"),
        (&supply.not_yet, "not_yet"),
        (&supply.no_answer, "no_answer"),
    ];
    let placed = lists
        .into_iter()
        .flat_map(|(ids, action)| ids.iter().map(move |id| (*id, action)));
    placed
        .map(|(id, action)| {
            let drawn = supply.let_through.contains(&id);
            let mut effect =
                ItemEffect::new(key(id), CONSUMER, if drawn { "sent" } else { action });
            effect.chance = eligible.contains(&id).then_some(supply.let_through_chance);
            effect.overridden_by = drawn.then(|| "let_through".to_owned());
            effect
        })
        .collect()
}

fn fallback_effects(offered: &[i64], waiting: &[i64]) -> Vec<ItemEffect> {
    let sent = offered.iter().map(|id| ItemEffect {
        overridden_by: Some(FALLBACK.to_owned()),
        ..ItemEffect::new(key(*id), CONSUMER, "sent")
    });
    let left = waiting
        .iter()
        .map(|id| ItemEffect::new(key(*id), CONSUMER, "no_answer"));
    sent.chain(left).collect()
}

pub(super) fn spawn_draws(decider: &Decider, rows: Vec<DrawRow>) {
    let rows: Vec<DrawRow> = rows
        .into_iter()
        .filter(|row| row.chance > 0.0 && row.chance < 1.0)
        .collect();
    if rows.is_empty() {
        return;
    }
    let persist = decider.persist().clone();
    tokio::spawn(async move {
        if let Err(error) = persist.lessons().record_lesson_draws(&rows).await {
            tracing::warn!(%error, draws = rows.len(), "lesson draws not recorded");
        }
    });
}

pub(super) fn record_later(
    pending: Option<Unrecorded>,
    composed: Value,
    applied: &'static str,
    effects: Vec<ItemEffect>,
) {
    let Some(pending) = pending else {
        return;
    };
    tokio::spawn(async move {
        pending.record_items(composed, applied, &effects).await;
    });
}

#[cfg(test)]
#[path = "asking_tests.rs"]
mod tests;
