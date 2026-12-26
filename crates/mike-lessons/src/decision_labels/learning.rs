use std::collections::{BTreeMap, HashMap};

use chrono::Utc;
use serde_json::{Value, json};

use super::sources::Collected;
use crate::lesson_use::sync::VARIANT as FITTED_BY_THE_LESSON_WORKER;

use crate::llm::decisions::learning::example_store::withdraw_what_no_longer_stands;
use crate::llm::decisions::learning::run_store::{Asked, questions};
use crate::llm::decisions::learning::{Step, Terms, learn_from_new_evidence};
use crate::settings::SettingsOverlay;
use crate::store::persistence::{PersistError, PersistHandle};

type Question = (String, String, String);

#[derive(Debug, Default)]
pub struct Studied {
    newest: HashMap<Question, i64>,
    pub collected: Collected,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LearningPass {
    pub steps: BTreeMap<Step, u64>,
    pub changed: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Every,
    WithNewExamples,
}

fn question(asked: &Asked) -> Question {
    (
        asked.point.clone(),
        asked.variant.clone(),
        asked.axis.clone(),
    )
}

impl Studied {
    fn is_new(&self, asked: &Asked) -> bool {
        self.newest
            .get(&question(asked))
            .is_none_or(|newest| *newest < asked.newest_example)
    }

    fn done(&mut self, asked: &Asked) {
        self.newest.insert(question(asked), asked.newest_example);
    }
}

impl LearningPass {
    pub fn is_useful(&self) -> bool {
        let fits = [Step::Kept, Step::Activated, Step::TakenBack];
        fits.iter().any(|step| self.count(*step) > 0)
    }

    pub fn count(&self, step: Step) -> u64 {
        self.steps.get(&step).copied().unwrap_or(0)
    }

    pub fn counts(&self) -> Value {
        json!({
            "models_tried": self.count(Step::Kept) + self.count(Step::Activated),
            "models_put_in_force": self.count(Step::Activated),
            "models_taken_back": self.count(Step::TakenBack),
            "questions_waiting_for_todays_answers": self.count(Step::Comparing),
            "questions_short_of_examples": self.count(Step::Insufficient),
            "changes": self.changed,
        })
    }

    fn take(&mut self, asked: &Asked, step: Step, reason: &str) {
        *self.steps.entry(step).or_default() += 1;
        let name = format!("{}/{}", asked.variant, asked.axis);
        tracing::info!(
            point = asked.point,
            axis = asked.axis,
            ?step,
            reason,
            "decision_labels: studied the evidence of a question"
        );
        if matches!(step, Step::Activated | Step::TakenBack) {
            self.changed.push(format!("{name}: {reason}"));
        }
    }
}

pub async fn learn(
    persist: &PersistHandle,
    overlay: &SettingsOverlay,
    decisions_are_on: bool,
    which: Which,
    studied: &mut Studied,
) -> Result<LearningPass, PersistError> {
    let mut pass = LearningPass::default();
    let (fitted_elsewhere, asked): (Vec<Asked>, Vec<Asked>) = questions(persist)
        .await?
        .into_iter()
        .filter(|asked| which == Which::Every || studied.is_new(asked))
        .partition(|asked| asked.variant == FITTED_BY_THE_LESSON_WORKER);
    for asked in &fitted_elsewhere {
        withdraw_what_no_longer_stands(persist, asked).await?;
    }
    for asked in &asked {
        let missing = studied
            .collected
            .missing_at(&asked.point)
            .map(str::to_owned);
        let terms = Terms {
            overlay,
            decisions_are_on,
            missing_evidence: missing.as_deref(),
            now: Utc::now(),
        };
        match learn_from_new_evidence(persist, asked, &terms).await {
            Ok((step, reason)) => {
                pass.take(asked, step, &reason);
                if missing.is_none() {
                    studied.done(asked);
                }
            }
            Err(error) => {
                tracing::warn!(%error, point = asked.point, axis = asked.axis, "decision_labels: a fit failed");
                pass.errors
                    .push(format!("{}/{}: {error}", asked.variant, asked.axis));
            }
        }
    }
    Ok(pass)
}
