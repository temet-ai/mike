use uuid::Uuid;

use super::super::rows_tests::{asked_bodies, decider, ready_session_in_project, shared_db, stub};
use super::*;
use crate::lesson_cache::{Choice, ChosenBy, LessonSnapshot};
use crate::store::persistence::test_support::seed_project;

fn placed(lesson: &InjectableLesson) -> Placed<'_> {
    Placed {
        lesson,
        relevance: 0.5,
        choice: Choice {
            rule: ChosenBy::Step,
            ..Choice::TEXT
        },
    }
}

fn answers(chances: &[(i64, f64)]) -> Value {
    let answers: Map<String, Value> = chances
        .iter()
        .map(|(id, noul)| (key(*id), json!({ "type": "noul", "noul": noul })))
        .collect();
    json!({
        "model": "small-1",
        "answers": answers,
        "usage": { "input_tokens": 10, "output_tokens": 1, "cost": 0.00001 },
    })
}

fn edited(file: &str) -> Step {
    Step {
        did: vec!["edit"],
        files: vec![file.to_owned()],
        ..Step::default()
    }
}

fn two_lessons() -> LessonSnapshot {
    let texts = ["check the migration", "write short posts"];
    let texts = texts.map(|text| ("correction".to_owned(), text.to_owned()));
    LessonSnapshot::from_pairs([(1, texts.to_vec())])
}

#[tokio::test]
async fn a_lesson_about_the_step_goes_out_and_an_answer_is_used_again_for_the_same_question_only()
-> anyhow::Result<()> {
    let db = shared_db().await?;
    let persist = db.persist().await?;
    let project = seed_project(persist.pool(), &format!("/step/{}", Uuid::new_v4())).await?;
    let session = ready_session_in_project(&persist, project).await?;
    let snapshot = two_lessons();
    let near: Vec<Placed<'_>> = snapshot.for_project(Some(1)).iter().map(placed).collect();
    let server = stub(200, answers(&[(1, 0.8), (2, 0.2)])).await;
    let decider = decider(&server, &persist);
    let (step, other_step) = (
        edited("db/migrations/002.sql"),
        edited("db/migrations/003.sql"),
    );
    let earlier = PromptContext::default();
    let at = |prompt: &'static str, step| AtStep {
        session: &session,
        prompt,
        earlier: &earlier,
        step,
        let_through: Share::default(),
    };
    let first = ask_at_step(&decider, &at("fix the issue", &step), &near).await;
    assert_eq!((first.held, first.no_answer), (1, 0));
    assert_eq!(first.kept.len(), 1);
    assert_eq!(first.kept[0].0, 1);
    assert_eq!(first.kept[0].1.map(|given| given.chance), Some(1.0));
    let again = ask_at_step(&decider, &at("fix the issue", &step), &near).await;
    assert_eq!(again, first);
    assert_eq!(asked_bodies(&server).await.len(), 1);

    let at_another = ask_at_step(&decider, &at("fix the issue", &other_step), &near).await;
    assert_eq!(asked_bodies(&server).await.len(), 2, "another step");
    let attempt = |answers: &StepAnswers| answers.kept[0].1.map(|given| given.attempt);
    assert_ne!(attempt(&at_another), attempt(&first));
    ask_at_step(&decider, &at("write the notes", &other_step), &near).await;
    assert_eq!(asked_bodies(&server).await.len(), 3, "another prompt");
    assert_eq!(decided::decision(&session, 1), None, "a prompt asks anew");
    Ok(())
}

#[test]
fn a_step_answer_is_found_only_for_its_own_step_prompt_revision_and_context() {
    let snapshot = two_lessons();
    let lesson = &snapshot.for_project(Some(1))[0];
    let revised = InjectableLesson {
        revision: 2,
        ..lesson.clone()
    };
    let (step, other_step) = (edited("a.rs"), edited("b.rs"));
    let earlier = PromptContext::default();
    let at = |prompt: &'static str, step| AtStep {
        session: "step-question",
        prompt,
        earlier: &earlier,
        step,
        let_through: Share::default(),
    };
    let asked = at("fix it", &step).question_about(lesson);
    for decision in [Decided::Held, Decided::Sent, Decided::NoAnswer] {
        let answer = Remembered {
            lesson_id: lesson.id,
            decision,
            asked: Some(asked.clone()),
            assignment: None,
            near: None,
        };
        decided::remember_at_step("step-question", 3, [answer]);
        let known = |context, question: &str| {
            decided::at_step("step-question", context, lesson.id, question)
                .map(|found| found.decision)
        };
        assert_eq!(known(3, &asked), Some(decision));
        assert_eq!(known(4, &asked), None, "another context");
        for other in [
            at("fix it", &other_step).question_about(lesson),
            at("test it", &step).question_about(lesson),
            at("fix it", &step).question_about(&revised),
        ] {
            assert_eq!(known(3, &other), None, "{decision:?}");
        }
    }
}

#[test]
fn a_drawn_lesson_goes_out_with_the_request_that_drew_it_and_with_no_other() {
    let snapshot = two_lessons();
    let near: Vec<Placed<'_>> = snapshot.for_project(Some(1)).iter().map(placed).collect();
    let (step, earlier) = (edited("a.rs"), PromptContext::default());
    let at = AtStep {
        session: "step-drawn-once",
        prompt: "fix it",
        earlier: &earlier,
        step: &step,
        let_through: Share::default(),
    };
    let attempt = Uuid::new_v4();
    let answered = |placed: &Placed<'_>, decision, assignment| Answered {
        lesson_id: placed.lesson.id,
        decision,
        chance: None,
        assignment,
        entered: None,
    };
    let mut drawn = answered(&near[0], Decided::Held, None);
    drawn.enter(
        Entered {
            lesson_id: near[0].lesson.id,
            chance: 0.5,
            drawn: true,
        },
        Some(attempt),
    );
    let about_the_step = answered(&near[1], Decided::Sent, Some(natural(attempt)));
    assert_eq!(drawn.decision, Decided::Sent);
    remember(&at, 3, (&near, &[drawn, about_the_step]));

    let for_the_same_question = |placed: &Placed<'_>| {
        let question = at.question_about(placed.lesson);
        decided::at_step(at.session, 3, placed.lesson.id, &question)
            .map(|found| (found.decision, found.assignment))
    };
    assert_eq!(for_the_same_question(&near[0]), Some((Decided::Held, None)));
    assert_eq!(
        for_the_same_question(&near[1]),
        Some((Decided::Sent, Some(natural(attempt))))
    );
}

#[test]
fn what_a_step_was_is_given_as_facts_of_its_own_beside_the_prompt() {
    let snapshot = LessonSnapshot::from_pairs([(
        1,
        vec![("correction".to_owned(), "check the migration".to_owned())],
    )]);
    let near: Vec<Placed<'_>> = snapshot.for_project(Some(1)).iter().map(placed).collect();
    let step = Step {
        did: vec!["check"],
        checks: vec!["cargo test"],
        failed: vec!["Bash"],
        ..Step::default()
    };
    let earlier = PromptContext::default();
    let at = AtStep {
        session: "step-facts",
        prompt: "fix the issue",
        earlier: &earlier,
        step: &step,
        let_through: Share::default(),
    };
    let facts = facts(&at, &near);
    assert_eq!(facts["task"], "fix the issue");
    let said = json!({ "did": ["check"], "checks": ["cargo test"], "failed": ["Bash"] });
    assert_eq!(facts["step"], said);
    assert_eq!(facts[LEARNING][key(1)]["did_check"], 1);
    assert_eq!(facts[LEARNING][key(1)]["step_match"], 0.5);
    assert_eq!(facts[LEARNING][key(1)]["names_the_work"], 1.0);
}

#[test]
fn what_mike_did_with_a_lesson_is_said_in_the_words_of_the_question() {
    let said = |decision| {
        Answered {
            lesson_id: 7,
            decision,
            chance: None,
            assignment: None,
            entered: None,
        }
        .effect()
        .effective
    };
    assert_eq!(said(Decided::Sent), Some(json!(true)));
    assert_eq!(said(Decided::Held), Some(json!(false)));
    assert_eq!(said(Decided::NoAnswer), None);
}

#[test]
fn a_drawn_lesson_goes_out_and_mikes_answer_stays_that_it_should_not() {
    let attempt = Uuid::new_v4();
    let answered = |drawn| {
        let mut one = Answered {
            lesson_id: 7,
            decision: Decided::Held,
            chance: Some(0.2),
            assignment: None,
            entered: None,
        };
        let entered = Entered {
            lesson_id: 7,
            chance: 0.05,
            drawn,
        };
        one.enter(entered, Some(attempt));
        one
    };
    let sent = answered(true);
    let assignment = sent.assignment.map(|one| (one.attempt, one.chance));
    assert_eq!(
        (sent.decision, assignment),
        (Decided::Sent, Some((attempt, 0.05)))
    );
    let kept = answered(false);
    assert_eq!((kept.decision, kept.assignment), (Decided::Held, None));

    let (sent, kept) = (sent.effect(), kept.effect());
    assert_eq!(
        (sent.action.as_str(), kept.action.as_str()),
        ("sent", "held")
    );
    assert_eq!(sent.effective, Some(json!(false)));
    assert_eq!(kept.effective, Some(json!(false)));
    assert_eq!((sent.chance, kept.chance), (Some(0.05), Some(0.05)));
    assert_eq!(sent.overridden_by.as_deref(), Some("let_through"));
    assert_eq!(kept.overridden_by, None);
}
