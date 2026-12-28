use super::clauses::{CLAUSE_MISSING_AT, CLAUSE_SHOWN_AT};
use super::judge::{CriterionText, JudgeInput};
use super::judge_jev::{
    CAVEAT_AT, Composed, FAIL_AT, PASS_AT, RUNS_CHECK_AT, criterion_answer, placed, proof_holds,
    questions, runs_check_key, runs_the_named_check,
};
use crate::launch::fleet::learned::outcome::{self, acting_on, came_to, named, overruled};
use crate::llm::decisions::point::Asked;
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ItemEffect, ItemTrace, LeftOut, Trace};

fn item_of(note: &str, criteria: &[CriterionText], question: &str) -> Option<String> {
    let (kind, place) = ["criterion_", "runs_check_", "caveat_", "clause_"]
        .iter()
        .find_map(|kind| Some((*kind, question.strip_prefix(kind)?)))?;
    let (place, part) = match place.split_once('_') {
        Some((place, part)) if kind == "clause_" => (place, Some(part)),
        _ => (place, None),
    };
    let criterion = criteria.get(place.parse::<usize>().ok()?.checked_sub(1)?)?;
    let part = part.map_or_else(String::new, |part| format!("/{part}"));
    Some(format!("{note}/{}{part}", criterion.id))
}

fn note_of(subject: &DecisionSubject) -> String {
    subject
        .message_uuid
        .map_or_else(|| "note".to_owned(), |note| format!("note:{note}"))
}

pub fn traced(input: &JudgeInput, subject: &DecisionSubject, call: usize) -> Trace {
    let note = note_of(subject);
    let all = questions(&input.criteria, &input.report);
    let items = all.keys().filter_map(|question| {
        Some((question.clone(), item_of(&note, &input.criteria, question)?))
    });
    let left_out = placed(&input.criteria)
        .filter(|(_, criterion)| call == 0 && runs_the_named_check(criterion, &input.report))
        .filter_map(|(place, _)| {
            let question_key = runs_check_key(place);
            Some(LeftOut {
                item: ItemTrace::of(item_of(&note, &input.criteria, &question_key)?),
                question_key,
                by: "the_command_is_the_named_check",
                score: None,
            })
        })
        .collect();
    let part = if call == 0 {
        String::new()
    } else {
        format!("/part:{}", call + 1)
    };
    Trace {
        subject_key: Some(format!("{note}{part}")),
        items: named(items),
        left_out,
        ..Trace::default()
    }
}

fn criterion_at<'a>(
    question: &str,
    criteria: &'a [CriterionText],
) -> Option<(usize, &'a CriterionText)> {
    let place: usize = question.strip_prefix("criterion_")?.parse().ok()?;
    Some((place, criteria.get(place.checked_sub(1)?)?))
}

fn action_for(question: &str, composed: &Composed, criteria: &[CriterionText]) -> &'static str {
    match (criterion_at(question, criteria), composed) {
        (_, Composed::Check) => "none",
        (None, _) => "counted",
        (Some(_), Composed::Pass { .. }) => "passed",
        (Some((_, criterion)), Composed::FailedCheck { criteria }) => {
            if criteria.contains(&criterion.id) {
                "failed"
            } else {
                "none"
            }
        }
    }
}

pub fn part_answer(asked: &Asked, question: &str) -> Option<bool> {
    let p = asked.noul(question)?;
    if question.starts_with("runs_check_") {
        Some(p >= RUNS_CHECK_AT)
    } else if question.starts_with("caveat_") {
        Some(p >= CAVEAT_AT)
    } else if p >= CLAUSE_SHOWN_AT {
        Some(true)
    } else {
        (p <= CLAUSE_MISSING_AT).then_some(false)
    }
}

pub fn acted_on(asked: &Asked, question: &str, input: &JudgeInput) -> Option<bool> {
    if let Some(at) = criterion_at(question, &input.criteria) {
        let met = criterion_answer(asked, at, &input.report)?;
        return (!met || proof_holds(input)).then_some(met);
    }
    part_answer(asked, question)
}

fn said(asked: &Asked, question: &str, input: &JudgeInput) -> Option<bool> {
    if criterion_at(question, &input.criteria).is_none() {
        return acted_on(asked, question, input);
    }
    match asked.noul(question)? {
        p if p >= PASS_AT => Some(true),
        p if p <= FAIL_AT => Some(false),
        _ => None,
    }
}

fn overruled_by(
    asked: &Asked,
    question: &str,
    (composed, input): (&Composed, &JudgeInput),
) -> Option<&'static str> {
    let said = said(asked, question, input)?;
    match acted_on(asked, question, input) {
        Some(answer) if answer == said => {
            matches!(composed, Composed::Check).then_some("left_to_the_model_judge")
        }
        _ if said => Some("the_report_does_not_show_it"),
        _ => Some("every_part_was_shown"),
    }
}

pub fn effects(
    (part, whole): (&Asked, &Asked),
    composed: &Composed,
    (input, subject): (&JudgeInput, &DecisionSubject),
    applies: bool,
) -> Vec<ItemEffect> {
    let note = note_of(subject);
    part.answers
        .keys()
        .filter_map(|question| {
            let item = item_of(&note, &input.criteria, question)?;
            let action = if applies {
                action_for(question, composed, &input.criteria)
            } else {
                "none"
            };
            let answer = acted_on(whole, question, input).filter(|_| !whole.failed());
            let effect = came_to(question, (outcome::VERDICT, item), action);
            Some(overruled(
                overruled_by(whole, question, (composed, input)),
                acting_on(answer.map(|answer| answer.to_string()), effect),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::judge_jev::compose;
    use super::*;
    use crate::launch::fleet::floor::Outcome;
    use crate::launch::fleet::leaves::ReportFacts;
    use crate::launch::fleet::leaves::proofs::Standing;
    use crate::llm::decisions::Answer;

    fn criterion(id: &str) -> CriterionText {
        CriterionText {
            id: id.to_owned(),
            text: format!("{id} holds"),
            check: "The tests of the parser pass.".to_owned(),
        }
    }

    #[test]
    fn each_question_is_about_a_named_part_of_the_report() {
        let criteria = [criterion("C1"), criterion("C2")];
        let item = |question| item_of("note:7", &criteria, question);
        assert_eq!(item("criterion_1").as_deref(), Some("note:7/C1"));
        assert_eq!(item("clause_2_10").as_deref(), Some("note:7/C2/10"));
        assert_eq!(item("criterion_3"), None);
        assert_eq!(item("other"), None);
    }

    #[test]
    fn only_the_criterion_that_was_not_met_is_failed() {
        let failed = Composed::FailedCheck {
            criteria: vec!["C2".to_owned()],
        };
        let criteria = [criterion("C1"), criterion("C2")];
        assert_eq!(action_for("criterion_1", &failed, &criteria), "none");
        assert_eq!(action_for("criterion_2", &failed, &criteria), "failed");
        assert_eq!(action_for("runs_check_2", &failed, &criteria), "counted");
        assert_eq!(
            action_for("criterion_2", &Composed::Check, &criteria),
            "none"
        );
    }

    fn input() -> JudgeInput {
        JudgeInput {
            task: "T1".to_owned(),
            criteria: vec![criterion("C1")],
            report: ReportFacts {
                commit: "abc".to_owned(),
                criteria: vec!["C1".to_owned()],
                exercised_command: "make test".to_owned(),
                exercised_exit: Some(0),
                exercised_output_ref: String::new(),
                exercised_output: String::new(),
                check_tests: Vec::new(),
                cited_receipts: Vec::new(),
                tests_changed: Vec::new(),
                unestablished: Vec::new(),
            },
            floor: Outcome::Passed {
                sha: "abc".to_owned(),
            },
            diffs: Vec::new(),
            open_obligations: Vec::new(),
            task_brief: String::new(),
            shared_with: Vec::new(),
            earlier_verdicts: Vec::new(),
            proofs: Vec::new(),
            exercised: None,
        }
    }

    fn nouls(answers: &[(&str, f64)]) -> Asked {
        let noul = |(question, noul): &(&str, f64)| {
            let answer = Answer::Noul {
                noul: *noul,
                confidence: None,
            };
            ((*question).to_owned(), answer)
        };
        Asked::answered(answers.iter().map(noul).collect())
    }

    #[test]
    fn a_criterion_left_to_the_model_judge_has_no_answer_mike_acted_on() {
        let of = |question: &str, p| acted_on(&nouls(&[(question, p)]), question, &input());
        assert_eq!(of("criterion_1", 0.9), Some(true));
        assert_eq!(of("criterion_1", 0.4), None);
        assert_eq!(of("criterion_1", 0.1), Some(false));
        assert_eq!(of("runs_check_1", 0.7), Some(false));
        assert_eq!(of("caveat_1", 0.6), Some(true));
        assert_eq!(of("clause_1_0", 0.8), Some(true));
        assert_eq!(of("clause_1_0", 0.5), None);
        assert_eq!(of("clause_1_0", 0.2), Some(false));
    }

    #[test]
    fn a_met_criterion_without_its_proof_is_overruled_and_an_unmet_one_is_handed_on() {
        let stale = JudgeInput {
            exercised: Some(Standing::Stale),
            ..input()
        };
        let of = |p| {
            let asked = nouls(&[("criterion_1", p)]);
            let composed = compose(&asked, &stale);
            effects(
                (&asked, &asked),
                &composed,
                (&stale, &DecisionSubject::default()),
                true,
            )
            .remove(0)
        };
        let met = of(0.99);
        assert_eq!(met.effective, None);
        assert_eq!(
            met.overridden_by.as_deref(),
            Some("the_report_does_not_show_it")
        );
        let unmet = of(0.01);
        assert_eq!(unmet.effective, Some(json!("false")));
        assert_eq!(unmet.action, "none");
        assert_eq!(
            unmet.overridden_by.as_deref(),
            Some("left_to_the_model_judge")
        );
    }

    #[test]
    fn an_answer_to_one_part_of_a_long_report_is_read_with_the_answers_to_all_parts() {
        let two = JudgeInput {
            criteria: vec![criterion("C1"), criterion("C2")],
            ..input()
        };
        let first = nouls(&[("criterion_1", 0.99)]);
        let whole = nouls(&[("criterion_1", 0.99), ("criterion_2", 0.6)]);
        let composed = compose(&whole, &two);
        assert_eq!(composed, Composed::Check);
        let found = effects(
            (&first, &whole),
            &composed,
            (&two, &DecisionSubject::default()),
            true,
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].effective, Some(json!("true")));
        assert_eq!(
            found[0].overridden_by.as_deref(),
            Some("left_to_the_model_judge")
        );
    }
}
