use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::Instant;

use super::beside_the_requests;
use super::choose::Field;
use super::compared::Compared;
use super::pairs::{
    Answers, GROUP, Pair, applied_score, asked_question, borderline, compose, state, within_reach,
};
use super::part::RepeatsSettings;
use crate::analysis::exchange::sources;
use crate::llm::decisions::learning;
use crate::llm::decisions::likeness::with_numbers;
use crate::llm::decisions::point::{Asked, Decider, point_mode};
use crate::llm::decisions::record::{DecisionMode, DecisionSubject};
use crate::llm::decisions::trace::{ByRule, ItemEffect, ItemTrace, Trace};
use crate::llm::decisions::{self, Answer};
use crate::parts::PartSettings as _;
use crate::repeated_asks::examples::numbers;
use crate::repeated_asks::{
    CONSUMER, MIN_SAME, POINT, QUESTION_SET, is_same, item_key, question_key, questions,
};
use crate::state::AppState;
use crate::store::persistence::eval_repo::EvalPersist as _;
use crate::store::persistence::improvement::repeats::{AskKind, PushbackPrompt};
use crate::store::persistence::improvement::repeats_kept::NewPairAnswer;
use crate::store::persistence::{PersistError, PersistHandle};

const CALLS_BEFORE_CHOOSING_AGAIN: usize = 8;
const ASK_FOR: Duration = Duration::from_secs(2 * 60);
const FAILURES_IN_A_ROW: usize = 2;
const MOST_TOLD_APART: usize = 40;

enum Call {
    Answered,
    Failed,
    NotCounted,
}

struct Asker {
    decider: Decider,
    calls_per_day: i64,
}

pub(super) struct Judge {
    persist: PersistHandle,
    asker: Option<Asker>,
    answered_by: String,
    applies: bool,
}

fn decider(state: &AppState) -> Option<Decider> {
    state.decision_env().and_then(|env| env.decider(POINT))
}

fn answered_by(decider: &Decider) -> String {
    match learning::version(POINT, QUESTION_SET) {
        Some(fitted) => format!("{} {fitted}", decider.model()),
        None => decider.model().to_owned(),
    }
}

fn turns_shown(group: &[(&PushbackPrompt, &PushbackPrompt)]) -> BTreeSet<i64> {
    group
        .iter()
        .flat_map(|(a, b)| [a, b])
        .flat_map(|prompt| [Some(prompt.turn_id), prompt.answers_turn])
        .flatten()
        .collect()
}

fn subject(group: &[(&PushbackPrompt, &PushbackPrompt)]) -> DecisionSubject {
    let items = group
        .iter()
        .enumerate()
        .map(|(n, (a, b))| {
            (
                question_key(n),
                ItemTrace::of(item_key(a.turn_id, b.turn_id)),
            )
        })
        .collect();
    DecisionSubject {
        trace: Trace {
            trigger: Some("repeats_page"),
            feature_version: Some("ask_pair_numbers_1".to_owned()),
            items,
            sources: sources(turns_shown(group)),
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

fn effects(
    same: Option<&[Option<f64>]>,
    group: &[(&PushbackPrompt, &PushbackPrompt)],
    applies: bool,
) -> Vec<ItemEffect> {
    group
        .iter()
        .enumerate()
        .map(|(n, (a, b))| {
            let answer = same.and_then(|same| same.get(n).copied().flatten());
            let action = match answer {
                Some(p) if applies && is_same(p) => "joined",
                Some(_) if applies => "kept_apart",
                _ => "none",
            };
            let mut effect = ItemEffect::new(question_key(n), CONSUMER, action);
            effect.effective = answer.map(|p| json!(is_same(p)));
            effect.destination = (action != "none").then(|| item_key(a.turn_id, b.turn_id));
            effect
        })
        .collect()
}

fn numbers_of(
    group: &[(&PushbackPrompt, &PushbackPrompt)],
    pairs: &[Pair],
) -> Vec<(String, Value)> {
    let own_ask = |prompt: &PushbackPrompt| !prompt.kind.is_some_and(AskKind::is_one_ask);
    group
        .iter()
        .zip(pairs)
        .enumerate()
        .filter(|(_, ((a, b), _))| own_ask(a) && own_ask(b))
        .map(|(n, ((a, b), pair))| {
            let numbers = numbers(&a.asked, &b.asked, f64::from(pair.cosine));
            (question_key(n), numbers)
        })
        .collect()
}

impl Judge {
    pub(super) fn that_asks(state: &AppState, persist: &PersistHandle) -> Option<Self> {
        let decider = decider(state);
        let calls_per_day = RepeatsSettings::in_force(&state.in_force).calls_per_day;
        let asker = decider.map(|decider| Asker {
            decider,
            calls_per_day,
        });
        Self::with(state, persist, asker)
    }

    pub(super) fn that_remembers(state: &AppState, persist: &PersistHandle) -> Option<Self> {
        Self::with(state, persist, None)
    }

    fn with(state: &AppState, persist: &PersistHandle, asker: Option<Asker>) -> Option<Self> {
        let decisions_on = state.in_force.toggles().decisions;
        let mode = point_mode(decisions_on, &state.in_force.settings(), POINT)?;
        let answered_by = answered_by(&decider(state)?);
        Some(Self {
            persist: persist.clone(),
            asker,
            answered_by,
            applies: mode == DecisionMode::On,
        })
    }

    pub(super) async fn refine(
        &self,
        mut compared: Compared,
        threshold: f32,
    ) -> Result<Compared, PersistError> {
        let mut answers = self.kept_answers(&compared.kept).await?;
        if let Some(asker) = &self.asker {
            self.note_told_apart(&asker.decider, &compared, threshold, &mut answers)
                .await?;
            (compared, answers) = self
                .ask_todays_share(asker, compared, answers, threshold)
                .await?;
        }
        if !self.applies {
            return Ok(compared);
        }
        beside_the_requests(move || {
            answers.write_into(&compared.kept, &mut compared.sim, threshold);
            compared
        })
        .await
    }

    async fn kept_answers(&self, kept: &[PushbackPrompt]) -> Result<Answers, PersistError> {
        let texts: Vec<String> = kept.iter().map(|p| p.asked.clone()).collect();
        let answers = self
            .persist
            .eval()
            .repeat_pair_answers(&asked_question(&self.answered_by), &texts)
            .await?;
        Ok(Answers::of(answers))
    }

    async fn ask_todays_share(
        &self,
        asker: &Asker,
        mut compared: Compared,
        mut answers: Answers,
        threshold: f32,
    ) -> Result<(Compared, Answers), PersistError> {
        let until = Instant::now() + ASK_FOR;
        let mut pairs;
        (compared, answers, pairs) = beside_the_requests(move || {
            let closest = borderline(&compared.sim, threshold);
            let pairs = answers.unanswered(&compared.kept, closest);
            (compared, answers, pairs)
        })
        .await?;
        let mut failures = 0;
        loop {
            let left = self.calls_left_today(asker).await?;
            if left == 0 {
                break;
            }
            if pairs.is_empty() {
                (compared, answers, pairs) = beside_the_requests(move || {
                    let pairs = Field::of(&compared, &answers, threshold).next_pairs(&answers);
                    (compared, answers, pairs)
                })
                .await?;
            }
            pairs.truncate(GROUP * left.min(CALLS_BEFORE_CHOOSING_AGAIN));
            if pairs.is_empty() {
                break;
            }
            for group in std::mem::take(&mut pairs).chunks(GROUP) {
                if failures == FAILURES_IN_A_ROW || Instant::now() >= until {
                    return Ok((compared, answers));
                }
                let call = self
                    .ask(
                        &asker.decider,
                        &compared.kept,
                        group,
                        threshold,
                        &mut answers,
                    )
                    .await?;
                match call {
                    Call::Answered => failures = 0,
                    Call::Failed => failures += 1,
                    Call::NotCounted => return Ok((compared, answers)),
                }
            }
        }
        Ok((compared, answers))
    }

    async fn note_told_apart(
        &self,
        decider: &Decider,
        compared: &Compared,
        threshold: f32,
        answers: &mut Answers,
    ) -> Result<(), PersistError> {
        let text = |at: usize| compared.kept[at].asked.as_str();
        let new: Vec<&Pair> = compared
            .told_apart
            .iter()
            .filter(|pair| within_reach(pair.cosine, threshold))
            .filter(|pair| {
                text(pair.i) != text(pair.j) && !answers.know(text(pair.i), text(pair.j))
            })
            .take(MOST_TOLD_APART)
            .collect();
        for some in new.chunks(GROUP) {
            let group: Vec<(&PushbackPrompt, &PushbackPrompt)> = some
                .iter()
                .map(|pair| (&compared.kept[pair.i], &compared.kept[pair.j]))
                .collect();
            let not_same = Answer::Noul {
                noul: 0.0,
                confidence: Some(1.0),
            };
            let asked = decider.settled_by_rule(
                QUESTION_SET,
                &state(&group),
                &questions(group.len()),
                &subject(&group),
                ByRule {
                    rule: "names_another_thing",
                    answers: (0..group.len())
                        .map(|n| (question_key(n), not_same.clone()))
                        .collect(),
                },
            );
            let same = vec![Some(0.0); group.len()];
            decider
                .mark_items(
                    &asked,
                    asked.composed(json!({ "score": 1.0 })),
                    "chosen",
                    &effects(Some(&same), &group, self.applies),
                )
                .await;
            self.keep(&asked, &group, &same, answers).await?;
        }
        Ok(())
    }

    async fn calls_left_today(&self, asker: &Asker) -> Result<usize, PersistError> {
        let made = decisions::store(&self.persist).calls_today(POINT).await?;
        Ok(usize::try_from(asker.calls_per_day - made).unwrap_or(0))
    }

    async fn ask(
        &self,
        decider: &Decider,
        kept: &[PushbackPrompt],
        pairs: &[Pair],
        threshold: f32,
        answers: &mut Answers,
    ) -> Result<Call, PersistError> {
        let group: Vec<(&PushbackPrompt, &PushbackPrompt)> =
            pairs.iter().map(|p| (&kept[p.i], &kept[p.j])).collect();
        let asked = decider
            .ask(
                QUESTION_SET,
                with_numbers(state(&group), numbers_of(&group, pairs)),
                questions(group.len()),
                subject(&group),
                json!({
                    "min_same": MIN_SAME,
                    "cosine_threshold": threshold,
                    "asks": group.iter().map(|(a, b)| item_key(a.turn_id, b.turn_id)).collect::<Vec<_>>(),
                }),
            )
            .await;
        let same = compose(&asked, group.len());
        let applied = if same.is_some() { "chosen" } else { "none" };
        let score = same.as_deref().map_or(0.0, applied_score);
        decider
            .mark_items(
                &asked,
                asked.composed(json!({ "score": score })),
                applied,
                &effects(same.as_deref(), &group, self.applies),
            )
            .await;
        let is_answered = same.is_some();
        if let Some(same) = same {
            self.keep(&asked, &group, &same, answers).await?;
        } else {
            for (a, b) in &group {
                answers.add(&a.asked, &b.asked, None);
            }
        }
        Ok(match (asked.record_id, is_answered) {
            (None, _) => Call::NotCounted,
            (Some(_), true) => Call::Answered,
            (Some(_), false) => Call::Failed,
        })
    }

    async fn keep(
        &self,
        asked: &Asked,
        group: &[(&PushbackPrompt, &PushbackPrompt)],
        same: &[Option<f64>],
        answers: &mut Answers,
    ) -> Result<(), PersistError> {
        let new: Vec<NewPairAnswer<'_>> = group
            .iter()
            .zip(same)
            .map(|((a, b), same)| NewPairAnswer {
                a: (a.turn_id, &a.asked),
                b: (b.turn_id, &b.asked),
                same: *same,
            })
            .collect();
        self.persist
            .eval()
            .keep_repeat_pair_answers(&asked_question(&self.answered_by), asked.record_id, &new)
            .await?;
        for answer in &new {
            answers.add(answer.a.1, answer.b.1, answer.same);
        }
        Ok(())
    }
}
