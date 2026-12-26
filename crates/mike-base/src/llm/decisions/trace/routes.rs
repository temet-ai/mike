use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};
use uuid::Uuid;

use super::application::{self, ItemEffect};
use super::entry::{
    AnswerRow, Asking, Attempt, Eligibility, Entry, Opportunity, Origin, answer_rows, role_of,
};
use super::writer::{self, Work};
use super::{ByFit, ByRule, Draft, NotAsked, take_features};
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::{Answer, Question, reuse};
use crate::store::persistence::PersistHandle;

pub fn skipped(persist: &PersistHandle, asking: &Asking<'_>, reason: &str) {
    let mut opportunity = Opportunity::of(asking, persist.host_machine())
        .not_eligible(Eligibility::PolicySkip, reason);
    opportunity.facts_are_kept_elsewhere();
    opportunity.features = json!({});
    put(persist, opportunity, None);
}

pub fn came_to(
    decider: &Decider,
    attempt_id: Option<Uuid>,
    done: (&Value, &str),
    effects: &[ItemEffect],
) {
    if let Some(attempt_id) = attempt_id {
        let rows = application::rows(attempt_id, decider.point, done, effects);
        application::apply(decider.persist(), decider.point, rows);
    }
}

fn put(persist: &PersistHandle, opportunity: Opportunity, attempt: Option<Attempt>) {
    let entry = Entry {
        opportunity,
        attempt,
    };
    writer::put(persist, Work::Attempt(Box::new(entry)));
}

impl Decider {
    fn asking<'a>(
        &'a self,
        variant: &'a str,
        state: &'a Value,
        questions: &'a BTreeMap<String, Question>,
        subject: &'a DecisionSubject,
    ) -> Asking<'a> {
        Asking {
            point: self.point,
            variant,
            state,
            questions,
            subject,
            mode: self.mode,
            at: chrono::Utc::now(),
        }
    }

    pub async fn reuse(
        &self,
        question_set: &'static str,
        state: &Value,
        questions: &BTreeMap<String, Question>,
        subject: &DecisionSubject,
        within: Duration,
    ) -> Option<Asked> {
        writer::written_soon(self.persist()).await;
        let mut facts = state.clone();
        let numbers = take_features(&mut facts);
        let numbers =
            Some(&numbers).filter(|given| given.as_object().is_some_and(|n| !n.is_empty()));
        let earlier =
            reuse::in_force(self, question_set, (&facts, numbers, questions), within).await?;
        let asking = self.asking(question_set, state, questions, subject);
        let rows = answer_rows("local_model", &earlier.answers)
            .into_iter()
            .map(|row| {
                let maker = earlier.makers.get(&row.question_key);
                row.made_by(maker)
            })
            .collect();
        let attempt_id =
            Draft::of(self, &asking, &json!({})).reused(earlier.record_id, &earlier.decision, rows);
        Some(Asked {
            attempt_id,
            reused_record_id: Some(earlier.record_id),
            ..Asked::answered(earlier.answers)
        })
    }

    pub fn settled_by_rule(
        &self,
        question_set: &'static str,
        state: &Value,
        questions: &BTreeMap<String, Question>,
        subject: &DecisionSubject,
        by: ByRule,
    ) -> Asked {
        let asking = self.asking(question_set, state, questions, subject);
        let opportunity = Opportunity::of(&asking, self.persist().host_machine())
            .not_eligible(Eligibility::SettledByRule, by.rule);
        let answerer = format!("rule/{}", by.rule);
        let rows = answer_rows("rule", &by.answers);
        self.settled_here(opportunity, (Origin::Rule, answerer), rows, by.answers)
    }

    pub fn settled_by_fit(
        &self,
        question_set: &'static str,
        state: &Value,
        questions: &BTreeMap<String, Question>,
        subject: &DecisionSubject,
        by: ByFit,
    ) -> Asked {
        let asking = self.asking(question_set, state, questions, subject);
        let opportunity = Opportunity::of(&asking, self.persist().host_machine())
            .with_the_numbers_a_fit_reads(&asking);
        let answerer = format!("local/learned+{}", by.digest);
        let rows = answer_rows("learned", &by.answers)
            .into_iter()
            .map(|row| AnswerRow {
                artifact_id: by.artifact_id,
                digest: Some(by.digest.clone()),
                ..row
            })
            .collect();
        self.settled_here(opportunity, (Origin::Fresh, answerer), rows, by.answers)
    }

    fn settled_here(
        &self,
        opportunity: Opportunity,
        (origin, answerer): (Origin, String),
        rows: Vec<AnswerRow>,
        answers: BTreeMap<String, Answer>,
    ) -> Asked {
        let attempt = Attempt {
            id: Uuid::new_v4(),
            role: role_of(self.mode),
            origin,
            outcome: "answered",
            error: None,
            answerer_revision: answerer.clone(),
            answerer,
            record_id: None,
            reused_record_id: None,
            thresholds: json!({}),
            asked_at: opportunity.first_asked_at,
            took_ms: None,
            deadline_ms: None,
            timing: None,
            answers: rows,
        };
        let attempt_id = attempt.id;
        put(self.persist(), opportunity, Some(attempt));
        Asked {
            attempt_id: Some(attempt_id),
            ..Asked::answered(answers)
        }
    }

    pub fn not_asked(
        &self,
        question_set: &'static str,
        state: &Value,
        subject: &DecisionSubject,
        why: NotAsked,
    ) {
        let (eligibility, reason) = match why {
            NotAsked::NoCandidates(reason) => (Eligibility::NoCandidates, reason),
            NotAsked::EvidenceMissing(reason) => (Eligibility::EvidenceMissing, reason),
        };
        let questions = BTreeMap::new();
        let asking = self.asking(question_set, state, &questions, subject);
        let opportunity = Opportunity::of(&asking, self.persist().host_machine())
            .not_eligible(eligibility, reason);
        put(self.persist(), opportunity, None);
    }
}
