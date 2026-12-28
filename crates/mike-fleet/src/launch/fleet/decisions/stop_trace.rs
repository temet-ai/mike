use chrono::{DateTime, Utc};
use serde_json::json;

use super::stop::{
    CLAIM_ABOVE, CLAIMS_DONE, Decision, QUESTION_SET, StopRequest, UNANSWERED, UNANSWERED_ABOVE,
    WAITING, WAITING_ABOVE, message_for_jev, questions,
};
use super::stop_facts::StopFacts;
use crate::launch::fleet::learned::outcome::{
    self, acting_on, by_rule, came_to, done, overruled, yes,
};
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ByRule, ItemEffect, Trace};

pub const OWN_AGENT_RUNNING: &str = "own_agent_running";

fn rule_of(facts: &StopFacts, decision: Decision) -> ByRule {
    let waits = || [(WAITING, yes(true))];
    if facts.check_passed_after_change {
        by_rule("check_passed_after_the_change", [])
    } else if facts.own_check_running {
        by_rule("own_check_running", waits())
    } else if facts.own_command_running.is_some() {
        by_rule("own_command_running", waits())
    } else if facts.own_agent_running.is_some() {
        by_rule(OWN_AGENT_RUNNING, waits())
    } else if facts.unchecked_changes() && facts.check_running {
        by_rule("a_check_is_running", waits())
    } else if facts.unchecked_changes() && decision == Decision::PushBack {
        by_rule("unchecked_changes", [])
    } else if facts.unchecked_changes() {
        by_rule("sent_back_once_already", [])
    } else if facts.report_filed_awaiting_verdict {
        by_rule("report_awaits_its_verdict", waits())
    } else {
        by_rule("report_passed", [])
    }
}

pub(super) fn subject_of(
    facts: &StopFacts,
    (session, fleet): (Option<i64>, i64),
    place: &str,
) -> DecisionSubject {
    DecisionSubject {
        trace: Trace {
            subject_key: (!place.is_empty()).then(|| place.to_owned()),
            ..Trace::default()
        },
        session_id: session,
        fleet_run_id: Some(fleet),
        seat: Some(facts.seat.clone()),
        ..DecisionSubject::default()
    }
}

pub fn acted_on(asked: &Asked, question: &str) -> Option<String> {
    let above = match question {
        CLAIMS_DONE => CLAIM_ABOVE,
        WAITING => WAITING_ABOVE,
        _ => UNANSWERED_ABOVE,
    };
    asked.noul(question).map(|p| (p > above).to_string())
}

pub(super) fn place_of(session: Option<i64>, at: DateTime<Utc>) -> String {
    session.map_or_else(String::new, |id| {
        format!("stop:{id}/{}", at.timestamp_millis())
    })
}

pub(super) fn overruled_by(
    asked: &Asked,
    (facts, request): (&StopFacts, &StopRequest),
    decision: Decision,
) -> Option<&'static str> {
    let is_so = |question| acted_on(asked, question).as_deref() == Some("true");
    let may_stop = is_so(WAITING)
        || is_so(UNANSWERED)
        || (is_so(CLAIMS_DONE) && facts.undelivered().is_none());
    if asked.failed() || may_stop || decision != Decision::LetThrough {
        None
    } else if facts.undelivered().is_none() {
        Some("nothing_is_missing")
    } else if request.stop_hook_active {
        Some("sent_back_once_already")
    } else {
        Some("sent_back_without_delivery")
    }
}

pub(super) fn effects(
    (asked, about): (&Asked, &[String]),
    (applied, overruled_by): (&str, Option<&str>),
    place: &str,
) -> Vec<ItemEffect> {
    about
        .iter()
        .map(|question| {
            let effect = came_to(question, (outcome::STOP, place.to_owned()), applied);
            overruled(overruled_by, acting_on(acted_on(asked, question), effect))
        })
        .collect()
}

pub(super) fn applied_as(decision: Decision) -> &'static str {
    match decision {
        Decision::PushBack => "pushed_back",
        Decision::LetThrough => "let_through",
        Decision::Off => "none",
    }
}

pub(super) async fn keep_what_the_rule_said(
    decider: &Decider,
    (facts, request): (&StopFacts, &StopRequest),
    (session, fleet): (Option<i64>, i64),
    decision: Decision,
) {
    let message = message_for_jev(request.final_message.as_deref().unwrap_or(""));
    let place = place_of(session, Utc::now());
    let questions = questions(!message.is_empty());
    let about: Vec<String> = questions.keys().cloned().collect();
    let asked = decider.settled_by_rule(
        QUESTION_SET,
        &facts.state(&message),
        &questions,
        &subject_of(facts, (session, fleet), &place),
        rule_of(facts, decision),
    );
    let verdict = json!({"task": facts.task, "seat": facts.seat, "decision": decision});
    let applied = done(decider, applied_as(decision));
    decider
        .mark_items(
            &asked,
            asked.composed(verdict),
            applied,
            &effects((&asked, &about), (applied, None), &place),
        )
        .await;
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::llm::decisions::Answer;

    #[test]
    fn each_question_records_the_answer_the_stop_was_decided_with() {
        let noul = |noul| Answer::Noul {
            noul,
            confidence: None,
        };
        let asked = Asked::answered(BTreeMap::from([
            (WAITING.to_owned(), noul(0.55)),
            (CLAIMS_DONE.to_owned(), noul(0.9)),
        ]));
        let place = place_of(Some(7), DateTime::UNIX_EPOCH);
        assert_eq!(place, "stop:7/0");
        let about = [CLAIMS_DONE, UNANSWERED, WAITING].map(str::to_owned);
        let found = effects((&asked, &about), ("let_through", None), &place);
        assert!(
            found
                .iter()
                .all(|e| e.destination.as_deref() == Some(place.as_str()))
        );
        let said: Vec<_> = found
            .iter()
            .map(|e| (e.question_key.as_str(), e.effective.clone()))
            .collect();
        assert_eq!(
            said,
            [
                (CLAIMS_DONE, Some(json!("true"))),
                (UNANSWERED, None),
                (WAITING, Some(json!("false"))),
            ]
        );
        let nowhere = place_of(None, DateTime::UNIX_EPOCH);
        assert_eq!(nowhere, "");
        let key = |place: &str| {
            let subject = subject_of(&StopFacts::default(), (Some(7), 9), place);
            subject.trace.subject_key
        };
        assert_eq!(key(&place).as_deref(), Some("stop:7/0"));
        assert_eq!(key(&nowhere), None);
    }

    #[test]
    fn a_rule_is_named_after_the_fact_that_settled_the_stop() {
        let own = StopFacts {
            own_check_running: true,
            ..StopFacts::default()
        };
        let rule = rule_of(&own, Decision::LetThrough);
        assert_eq!(rule.rule, "own_check_running");
        assert!(rule.answers.contains_key(WAITING));
        let agent = StopFacts {
            own_agent_running: Some("Review the parser".into()),
            uncommitted: vec!["a.rs".into()],
            ..StopFacts::default()
        };
        let rule = rule_of(&agent, Decision::LetThrough);
        assert_eq!(rule.rule, OWN_AGENT_RUNNING);
        assert!(rule.answers.contains_key(WAITING));
        let changed = StopFacts {
            uncommitted: vec!["a.rs".into()],
            ..StopFacts::default()
        };
        let rule = rule_of(&changed, Decision::PushBack);
        assert_eq!(rule.rule, "unchecked_changes");
    }

    #[test]
    fn a_seat_that_owes_nothing_or_was_sent_back_often_enough_overrules_the_answers() {
        let noul = |noul| Answer::Noul {
            noul,
            confidence: None,
        };
        let of = |waiting| {
            Asked::answered(BTreeMap::from([
                (WAITING.to_owned(), noul(waiting)),
                (CLAIMS_DONE.to_owned(), noul(0.01)),
            ]))
        };
        let facts = StopFacts {
            must_report: true,
            ..StopFacts::default()
        };
        let first = StopRequest::default();
        let again = StopRequest {
            stop_hook_active: true,
            ..StopRequest::default()
        };
        let by =
            |asked: &Asked, request, decision| overruled_by(asked, (&facts, request), decision);
        let (busy, idle) = (of(0.99), of(0.01));
        assert_eq!(by(&busy, &again, Decision::LetThrough), None);
        assert_eq!(by(&idle, &first, Decision::PushBack), None);
        assert_eq!(
            by(&idle, &again, Decision::LetThrough),
            Some("sent_back_once_already")
        );
        assert_eq!(
            by(&idle, &first, Decision::LetThrough),
            Some("sent_back_without_delivery")
        );
        let owes_nothing = StopFacts::default();
        assert_eq!(
            overruled_by(&idle, (&owes_nothing, &first), Decision::LetThrough),
            Some("nothing_is_missing")
        );
    }
}
