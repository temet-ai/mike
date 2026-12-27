use serde_json::json;
use uuid::Uuid;

use super::asking::{CONSUMER, spawn_draws};
use super::decided::context_of;
use super::questions::{key, questions};
use super::{Candidate, POLICY};
use crate::lesson_cache::InjectableLesson;
use crate::lesson_delivery::DeliveredLesson;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ByRule, ItemEffect};
use crate::llm::decisions::{Answer, asked_for};
use crate::session_state::actors::{self, Decision};
use crate::store::persistence::lesson_injections::draws::DrawRow;

const STAGE: &str = "model_need";

// The draw needs a numeric revision and the words as delivered. Building the
// client payload would also allocate its strings and hash a revision for the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lesson<'a> {
    pub id: i64,
    pub rev: i32,
    pub kind: &'a str,
    pub text: &'a str,
}

impl<'a> From<&'a DeliveredLesson> for Lesson<'a> {
    fn from(row: &'a DeliveredLesson) -> Self {
        Self {
            id: row.id,
            rev: row.rev,
            kind: &row.kind,
            text: &row.text,
        }
    }
}

impl<'a> From<&'a InjectableLesson> for Lesson<'a> {
    fn from(row: &'a InjectableLesson) -> Self {
        Self {
            id: row.id,
            rev: row.revision,
            kind: &row.kind,
            text: row.text.trim(),
        }
    }
}

pub(crate) fn acting(decider: &Decider, session: &str) -> Option<i64> {
    if asked_for::now() == asked_for::AskedFor::Nothing {
        return None;
    }
    let id = super::session_db_id(decider, session)?;
    let decision = actors::decide_cached(Some(decider.persist()), &POLICY, id);
    (decision == Decision::Act).then_some(id)
}

pub(crate) fn record(
    decider: &Decider,
    (session, session_id): (&str, i64),
    model: &str,
    lesson: Lesson<'_>,
    chance: f64,
    drawn: bool,
) -> Option<Uuid> {
    let id = lesson.id;
    let question = Candidate {
        id,
        kind: lesson.kind,
        text: lesson.text,
        situational: false,
        topic_line: false,
    };
    let facts =
        json!({"model":model, "lessons":{id.to_string():{"revision":lesson.rev}}, "chance":chance});
    let subject = DecisionSubject {
        session_id: Some(session_id),
        ..DecisionSubject::default()
    };
    let asked = decider.settled_by_rule(
        "model_need_v1",
        &facts,
        &questions(&[question]),
        &subject,
        ByRule {
            rule: STAGE,
            answers: [(
                key(id),
                Answer::Noul {
                    noul: 1.0,
                    confidence: None,
                },
            )]
            .into(),
        },
    );
    let attempt_id = asked.attempt_id?;
    asked_for::asked(decider.persist(), Some(attempt_id));
    spawn_draws(
        decider,
        vec![DrawRow {
            attempt_id,
            lesson_id: id,
            session_id,
            lesson_revision: Some(lesson.rev),
            context_id: context_of(session),
            stage: STAGE,
            chance,
            drawn,
        }],
    );
    let applied = if drawn { "sent" } else { "held" };
    let mut effect = ItemEffect::new(key(id), CONSUMER, applied);
    effect.chance = Some(chance);
    effect.overridden_by = (!drawn).then(|| STAGE.to_owned());
    let decider = decider.clone();
    let composed = json!({"verdict":{"decided_by":STAGE,"model":model}});
    tokio::spawn(async move {
        decider
            .mark_items(&asked, composed, applied, &[effect])
            .await;
    });
    Some(attempt_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lesson_cache::snapshot::LessonSnapshot;

    #[test]
    fn a_proxy_draw_sees_the_same_words_and_revision_as_a_client_draw() {
        let project = 3;
        let snapshot = LessonSnapshot::from_pairs([(
            project,
            vec![(
                "correction".to_owned(),
                "  Check the test tiers.\n".to_owned(),
            )],
        )]);
        let row = &snapshot.for_project(Some(project))[0];
        let delivered = DeliveredLesson::of(row);
        let lesson = Lesson::from(row);
        assert_eq!(lesson, Lesson::from(&delivered));
        assert_eq!(lesson.text, "Check the test tiers.");
        assert!(std::ptr::eq(lesson.kind, row.kind.as_str()));
        assert!(std::ptr::eq(lesson.text, row.text.trim()));
    }
}
