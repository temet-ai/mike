use std::time::Duration;

use serde_json::json;
use tokio::time::Instant;

use super::choose::Field;
use super::pairs::{
    Answers, GROUP, MIN_SAME, POINT, Pair, QUESTION_SET, applied_score, asked_question, borderline,
    compose, questions, state,
};
use super::part::RepeatsSettings;
use super::{Compared, beside_the_requests};
use crate::llm::decisions;
use crate::llm::decisions::point::{Asked, Decider, point_mode};
use crate::llm::decisions::record::{DecisionMode, DecisionSubject};
use crate::parts::PartSettings as _;
use crate::state::AppState;
use crate::store::persistence::eval_repo::EvalPersist as _;
use crate::store::persistence::improvement::repeats::PushbackPrompt;
use crate::store::persistence::improvement::repeats_kept::NewPairAnswer;
use crate::store::persistence::{PersistError, PersistHandle};

const CALLS_BEFORE_CHOOSING_AGAIN: usize = 8;
const ASK_FOR: Duration = Duration::from_secs(2 * 60);
const FAILURES_IN_A_ROW: usize = 2;

struct Asker {
    decider: Decider,
    calls_per_day: i64,
}

pub(super) struct Judge {
    persist: PersistHandle,
    asker: Option<Asker>,
    applies: bool,
}

impl Judge {
    pub(super) fn that_asks(state: &AppState, persist: &PersistHandle) -> Option<Self> {
        let decider = state.decision_env().and_then(|env| env.decider(POINT));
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
        Some(Self {
            persist: persist.clone(),
            asker,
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
            (compared, answers) = self
                .ask_todays_share(asker, compared, answers, threshold)
                .await?;
        }
        if self.applies {
            answers.write_into(&compared.kept, &mut compared.sim, threshold);
        }
        Ok(compared)
    }

    async fn kept_answers(&self, kept: &[PushbackPrompt]) -> Result<Answers, PersistError> {
        let texts: Vec<String> = kept.iter().map(|p| p.asked.clone()).collect();
        let answers = self
            .persist
            .eval()
            .repeat_pair_answers(&asked_question(), &texts)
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
        let made = decisions::store(&self.persist).calls_today(POINT).await?;
        let mut left = usize::try_from(asker.calls_per_day - made).unwrap_or(0);
        let until = Instant::now() + ASK_FOR;
        let mut pairs;
        (compared, answers, pairs) = beside_the_requests(move || {
            let closest = borderline(&compared.sim, threshold);
            let pairs = answers.unanswered(&compared.kept, closest);
            (compared, answers, pairs)
        })
        .await?;
        let mut failures = 0;
        while left > 0 {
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
                let is_answered = self
                    .ask(
                        &asker.decider,
                        &compared.kept,
                        group,
                        threshold,
                        &mut answers,
                    )
                    .await?;
                failures = if is_answered { 0 } else { failures + 1 };
                left -= 1;
            }
        }
        Ok((compared, answers))
    }

    async fn ask(
        &self,
        decider: &Decider,
        kept: &[PushbackPrompt],
        pairs: &[Pair],
        threshold: f32,
        answers: &mut Answers,
    ) -> Result<bool, PersistError> {
        let group: Vec<(&PushbackPrompt, &PushbackPrompt)> =
            pairs.iter().map(|p| (&kept[p.i], &kept[p.j])).collect();
        let asked = decider
            .ask(
                QUESTION_SET,
                state(&group),
                questions(group.len()),
                DecisionSubject::default(),
                json!({ "min_same": MIN_SAME, "cosine_threshold": threshold }),
            )
            .await;
        let same = compose(&asked, group.len());
        let applied = if same.is_some() { "chosen" } else { "none" };
        let score = same.as_deref().map_or(0.0, applied_score);
        decider
            .mark(&asked, asked.composed(json!({ "score": score })), applied)
            .await;
        let Some(same) = same else {
            for (a, b) in &group {
                answers.add(&a.asked, &b.asked, None);
            }
            return Ok(false);
        };
        self.keep(&asked, &group, &same, answers).await?;
        Ok(true)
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
            .keep_repeat_pair_answers(&asked_question(), asked.record_id, &new)
            .await?;
        for answer in &new {
            answers.add(answer.a.1, answer.b.1, answer.same);
        }
        Ok(())
    }
}
