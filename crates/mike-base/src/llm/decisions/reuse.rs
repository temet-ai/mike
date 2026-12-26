use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::Value;
use uuid::Uuid;

use super::point::Decider;
use super::trace::{Decided, Maker};
use super::{Answer, Question};

const IN_FORCE_SQL: &str = "SELECT r.id, r.answers,
        (SELECT coalesce(jsonb_object_agg(i.question_key, jsonb_build_object(
                             'artifact_id', w.artifact_id, 'digest', w.digest,
                             'probability', w.probability, 'shares', w.shares)), '{}'::jsonb)
           FROM decisions.attempt_answers w
           JOIN decisions.items i ON i.id = w.item_id
          WHERE w.attempt_id = a.id AND w.decides),
        o.id, o.subject_key, s.state_hash
   FROM decisions.records r
   JOIN decisions.attempts a ON a.record_id = r.id
   JOIN decisions.opportunities o ON o.id = a.opportunity_id
   JOIN decisions.snapshots s ON s.opportunity_id = o.id
  WHERE r.point = $1
    AND r.question_set = $2
    AND r.created_at >= now() - ($5 * interval '1 second')
    AND r.outcome = 'ok'
    AND r.error IS NULL
    AND r.question_refusals = 0
    AND r.answers IS NOT NULL
    AND r.state = $3
    AND r.questions = $4
    AND r.mode = $6
    AND a.outcome = 'answered'
    AND a.answerer_revision = $7
    AND ($8::jsonb IS NULL OR s.features = $8
         OR NOT EXISTS (SELECT 1 FROM decisions.attempt_answers w
                         WHERE w.attempt_id = a.id AND w.method = 'learned'))
  ORDER BY r.created_at DESC, r.id DESC
  LIMIT 1";

fn parsed(answers: Value) -> Option<BTreeMap<String, Answer>> {
    let parsed: BTreeMap<String, Answer> = serde_json::from_value(answers).ok()?;
    let usable = !parsed.is_empty() && !parsed.values().any(Answer::is_refusal);
    usable.then_some(parsed)
}

pub(super) struct InForce {
    pub record_id: i64,
    pub answers: BTreeMap<String, Answer>,
    pub makers: BTreeMap<String, Maker>,
    pub decision: Decided,
}

pub(super) async fn in_force(
    decider: &Decider,
    question_set: &str,
    (facts, numbers, questions): (&Value, Option<&Value>, &BTreeMap<String, Question>),
    within: Duration,
) -> Option<InForce> {
    if super::learning::dialogue::active(decider.point, question_set, questions) {
        return None;
    }
    let questions = serde_json::to_value(questions).ok()?;
    let point = decider.point;
    let (record_id, answers, makers, opportunity_id, subject_key, facts_hash) =
        crate::metrics::time_db("decision_answers_in_force", async {
            sqlx::query_as::<_, (i64, Value, Value, Uuid, String, String)>(IN_FORCE_SQL)
                .bind(point)
                .bind(question_set)
                .bind(facts)
                .bind(questions)
                .bind(within.as_secs_f64())
                .bind(decider.mode.as_str())
                .bind(decider.answerer_revision(question_set))
                .bind(numbers)
                .fetch_optional(decider.persist().pool())
                .await
        })
        .await
        .map_err(|error| tracing::warn!(%error, point, "decisions: reuse lookup failed"))
        .ok()??;
    Some(InForce {
        record_id,
        answers: parsed(answers)?,
        makers: serde_json::from_value(makers).unwrap_or_default(),
        decision: Decided {
            opportunity_id,
            subject_key,
            facts_hash,
        },
    })
}
