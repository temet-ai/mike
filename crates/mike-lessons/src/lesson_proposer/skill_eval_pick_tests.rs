use super::*;
use crate::llm::decisions::Answer;
use crate::llm::decisions::learning::example::options_in;
use crate::llm::decisions::learning::reading::THIS_QUESTION;

fn entries() -> Vec<(String, String)> {
    vec![
        ("deploy-proxy".to_owned(), "Deploy the proxy".to_owned()),
        ("db-migrations".to_owned(), "Write migrations".to_owned()),
    ]
}

fn pick(key: &str, p: f64) -> Answer {
    Answer::Choice {
        choice: key.to_owned(),
        probabilities: BTreeMap::from([(key.to_owned(), p)]),
        confidence: None,
    }
}

fn standing(answers: BTreeMap<String, Answer>, count: usize) -> Standing {
    let mut standing = Standing::default();
    standing.add(&Asked::answered(answers), 1..=count);
    standing
}

#[test]
fn choices_a_skill_above_the_floor_is_loaded_and_none_loads_nothing() -> anyhow::Result<()> {
    let standing = standing(
        BTreeMap::from([
            (question_key(1), pick("deploy-proxy", 0.9)),
            (question_key(2), pick(NONE_KEY, 0.8)),
            (question_key(3), pick("deploy-proxy", 0.3)),
        ]),
        3,
    );
    let choices = choices(&standing, 3).ok_or_else(|| anyhow::anyhow!("expected answers"))?;
    assert_eq!(choices[0].message, 1);
    assert_eq!(choices[0].load, vec!["deploy-proxy".to_owned()]);
    assert!(choices[1].load.is_empty());
    assert!(choices[2].load.is_empty());
    Ok(())
}

#[test]
fn a_question_is_one_choice_over_the_skills_and_none() -> anyhow::Result<()> {
    let Question::Choice {
        criteria,
        instructions,
    } = question(&entries(), 2)
    else {
        anyhow::bail!("expected a choice question");
    };
    assert!(instructions.contains("message 2"));
    assert!(criteria.contains_key(NONE_KEY));
    assert!(criteria.contains_key("db-migrations"));
    assert_eq!(
        state("a project", &["first", "second"])["messages"][1]["number"],
        2
    );
    Ok(())
}

fn many(count: usize) -> Vec<(String, String)> {
    (0..count)
        .map(|n| (format!("skill-{n:02}"), format!("does thing {n}")))
        .collect()
}

#[test]
fn what_mike_would_load_has_the_cut_off_of_a_live_round() {
    let said = |answer: Answer| {
        effective_skill(&BTreeMap::from([(question_key(1), answer)]), &Value::Null)
    };
    assert_eq!(said(pick("skill-60", 0.8)).as_deref(), Some("skill-60"));
    assert_eq!(said(pick("skill-60", 0.4)).as_deref(), Some(NONE_KEY));
    assert_eq!(said(pick(NONE_KEY, 0.9)).as_deref(), Some(NONE_KEY));
    assert_eq!(said(Answer::Refusal), None);
    assert_eq!(effective_skill(&BTreeMap::new(), &Value::Null), None);
}

#[test]
fn every_skill_on_offer_has_its_numbers_so_a_fitted_model_and_a_blind_answer_fit_the_question() {
    let skills = many(67);
    for round in rounds::split(&skills) {
        let Question::Choice { criteria, .. } = question(&round, 1) else {
            panic!("expected a choice question");
        };
        let numbers = of_message("tap the button", &round, &History::new());
        let named = numbers.as_object().cloned().unwrap_or_default();
        assert!(options_in(named.keys()).into_iter().eq(criteria.keys()));
    }
}

#[test]
fn a_round_about_several_messages_is_read_for_the_message_it_was_kept_for() {
    let round = BTreeMap::from([
        (question_key(1), pick("skill-01", 0.9)),
        (question_key(4), pick("skill-07", 0.9)),
    ]);
    let ask = json!({ THIS_QUESTION: question_key(4) });
    assert_eq!(effective_skill(&round, &ask).as_deref(), Some("skill-07"));
    assert_eq!(effective_skill(&round, &json!({})), None);
}

type Marked = (String, Option<Value>, Option<String>);

fn marked(asked: &Asked, applies: bool) -> (&'static str, Vec<Marked>) {
    let offered = Offered::from([(1, entries()), (2, entries())]);
    let items = effects(asked, &offered, Some(7), applies)
        .into_iter()
        .map(|effect| (effect.action, effect.effective, effect.destination))
        .collect();
    (applied_mark(asked, applies), items)
}

#[test]
fn answers_only_compared_are_kept_and_count_in_no_draft_test() {
    let asked = Asked::answered(BTreeMap::from([
        (question_key(1), pick("deploy-proxy", 0.9)),
        (question_key(2), pick(NONE_KEY, 0.8)),
    ]));
    let skills = [json!("deploy-proxy"), json!(NONE_KEY)];
    let counted = "counted_in_the_draft_test";
    let all = |action: &str, place: Option<String>| -> Vec<Marked> {
        skills
            .iter()
            .map(|skill| (action.to_owned(), Some(skill.clone()), place.clone()))
            .collect()
    };

    assert_eq!(marked(&asked, false), ("none", all("none", None)));
    assert_eq!(
        marked(&asked, true),
        ("chosen", all(counted, Some(destination(7))))
    );
}

#[test]
fn a_failed_round_counts_in_no_draft_test_even_when_it_applies() {
    let failed = Asked {
        answers: BTreeMap::from([(question_key(1), pick("deploy-proxy", 0.9))]),
        ..Asked::failed_with("timeout")
    };
    let kept = ("none".to_owned(), Some(json!("deploy-proxy")), None);
    let unanswered = ("none".to_owned(), None, None);
    assert_eq!(marked(&failed, true), ("none", vec![kept, unanswered]));
}
