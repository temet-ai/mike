use std::collections::BTreeMap;

use serde_json::json;

use super::cutoffs::Cutoffs;
use super::fit::fit;
use super::made_up_cases::{alone_with_the_models_in_force_now, ranked, yes_no};
use super::model::Model;
use super::served::{CALLER_CUT_OFF, NO_CUT_OFF_KNOWN, Served, put_in_force};
use super::{answer, case, features_of, predict, stripped, version};
use crate::llm::decisions::{Answer, NoulCriteria, Question};

fn fitted(rows: &[case::Evidence], decides_from: f64) -> anyhow::Result<Model> {
    let cases = case::cases_of(rows, &std::collections::BTreeSet::new());
    let all: Vec<&case::Case> = cases.usable.iter().collect();
    let (train, calibration) = all.split_at(all.len() * 4 / 5);
    let mut fitted = fit(train, calibration).ok_or_else(|| anyhow::anyhow!("nothing fitted"))?;
    fitted.model.decides_from = decides_from;
    Ok(fitted.model)
}

fn serve(axis: &str, model: Model) -> Served {
    Served {
        point: "a_point".to_owned(),
        variant: "a_point_v1".to_owned(),
        axis: axis.to_owned(),
        artifact_id: 7,
        digest: model.digest(),
        model,
        cutoffs_now: Some(Cutoffs::none_needed()),
        whole_call: false,
    }
}

fn yes_or_no() -> Question {
    Question::Noul {
        instructions: "Is it?".to_owned(),
        criteria: NoulCriteria {
            yes: "It is.".to_owned(),
            no: "It is not.".to_owned(),
        },
    }
}

fn which(options: &[&str]) -> Question {
    Question::Choice {
        instructions: "Which?".to_owned(),
        criteria: options
            .iter()
            .map(|o| ((*o).to_owned(), String::new()))
            .collect(),
    }
}

#[test]
fn answer_uses_the_callers_numbers_and_only_for_the_question_that_was_fitted() -> anyhow::Result<()>
{
    let _alone = alone_with_the_models_in_force_now();
    put_in_force(vec![serve("item_*", fitted(&yes_no(400, 0.5), 0.7)?)]);
    let state = json!({
        "text": "as the prompt has it",
        "_learning": {"item_3": {"signal": 0.99, "noise": 0.5, "always": 1}},
    });
    let questions = BTreeMap::from([
        ("item_3".to_owned(), yes_or_no()),
        ("other_3".to_owned(), yes_or_no()),
    ]);

    let answers = answer("a_point", "a_point_v1", &state, &questions);

    assert_eq!(answers.len(), 1);
    let learned = answers
        .get("item_3")
        .ok_or_else(|| anyhow::anyhow!("no answer"))?;
    assert!(learned.decides && learned.text == "true");
    assert!(matches!(learned.answer, Answer::Noul { noul, .. } if noul > 0.7));
    assert!(answer("a_point", "a_point_v2", &state, &questions).is_empty());
    let without = BTreeMap::from([("item_4".to_owned(), yes_or_no())]);
    assert!(answer("a_point", "a_point_v1", &state, &without).is_empty());
    let numbers = features_of("item_3", &state);
    assert_eq!(
        predict("a_point", "a_point_v1", "item_*", &numbers),
        Some(("true".to_owned(), learned.confidence))
    );
    assert_eq!(stripped(state), json!({"text": "as the prompt has it"}));
    assert!(version("a_point", "a_point_v1").is_some());
    assert_eq!(version("a_point", "a_point_v2"), None);
    Ok(())
}

#[test]
fn answer_among_options_is_given_only_for_the_options_that_were_offered() -> anyhow::Result<()> {
    let _alone = alone_with_the_models_in_force_now();
    put_in_force(vec![serve("which", fitted(&ranked(400), 0.3)?)]);
    let state = json!({"_learning": {"which": {
        "opt/a/overlap": 0.9, "opt/a/age": 0.1, "opt/none/overlap": 0.1, "opt/none/age": 0.9,
    }}});
    let asked = |options: &[&str]| {
        let questions = BTreeMap::from([("which".to_owned(), which(options))]);
        answer("a_point", "a_point_v1", &state, &questions)
    };

    let learned = asked(&["a", "none"]);

    let learned = learned
        .get("which")
        .ok_or_else(|| anyhow::anyhow!("no answer"))?;
    assert_eq!(learned.text, "a");
    assert!(asked(&["a", "b", "none"]).is_empty());
    Ok(())
}

#[test]
fn answer_among_paths_is_given_for_paths_never_seen_and_not_for_a_changed_list()
-> anyhow::Result<()> {
    let _alone = alone_with_the_models_in_force_now();
    put_in_force(vec![serve("which", fitted(&ranked(400), 0.3)?)]);
    let state = json!({"_learning": {"which": {
        "opt/rules/a.md/overlap": 0.9, "opt/rules/a.md/age": 0.1,
        "opt/rules/b.md/overlap": 0.2, "opt/rules/b.md/age": 0.8,
        "opt/none/overlap": 0.1, "opt/none/age": 0.9,
    }}});
    let asked = |options: &[&str]| {
        let questions = BTreeMap::from([("which".to_owned(), which(options))]);
        answer("a_point", "a_point_v1", &state, &questions)
    };

    let answers = asked(&["none", "rules/a.md", "rules/b.md"]);

    let learned = answers
        .get("which")
        .ok_or_else(|| anyhow::anyhow!("no answer"))?;
    assert_eq!(learned.text, "rules/a.md");
    assert!(
        asked(&["none", "rules/b.md"]).is_empty(),
        "a is shown no more"
    );
    assert!(asked(&["none", "rules/a.md", "rules/c.md"]).is_empty());
    Ok(())
}

#[test]
fn answer_from_a_fixed_list_is_given_when_an_option_was_never_seen_in_training()
-> anyhow::Result<()> {
    let _alone = alone_with_the_models_in_force_now();
    let mut rows = yes_no(400, 0.5);
    for row in &mut rows {
        row.target = if row.target == "true" {
            "retry"
        } else {
            "repair"
        }
        .to_owned();
    }
    put_in_force(vec![serve("next", fitted(&rows, 0.5)?)]);
    let state = json!({"_learning": {"next": {"signal": 0.99, "noise": 0.5, "always": 1}}});
    let asked = |options: &[&str]| {
        let questions = BTreeMap::from([("next".to_owned(), which(options))]);
        answer("a_point", "a_point_v1", &state, &questions)
    };

    let answers = asked(&["ask", "repair", "retry"]);

    let learned = answers
        .get("next")
        .ok_or_else(|| anyhow::anyhow!("no answer"))?;
    assert_eq!(learned.text, "retry");
    assert!(
        matches!(&learned.answer, Answer::Choice { probabilities, .. }
        if probabilities.len() == 3 && probabilities.get("ask") == Some(&0.0))
    );
    assert!(asked(&["ask", "retry"]).is_empty());
    Ok(())
}

#[test]
fn answer_below_todays_cutoff_is_only_a_comparison_and_keeps_its_real_chance() -> anyhow::Result<()>
{
    let _alone = alone_with_the_models_in_force_now();
    let state = json!({"_learning": {"item_3": {"signal": 0.99, "noise": 0.5, "always": 1}}});
    let questions = BTreeMap::from([("item_3".to_owned(), yes_or_no())]);
    let mut served = serve("item_*", fitted(&yes_no(400, 0.5), 0.5)?);
    let mut versions = Vec::new();
    let numbers = features_of("item_3", &state);
    let inputs = case::Inputs::of(&numbers).ok_or_else(|| anyhow::anyhow!("not readable"))?;
    let real = served
        .model
        .tell(&inputs)
        .ok_or_else(|| anyhow::anyhow!("no chance"))?
        .confidence;
    for (cutoffs_now, set_aside_by) in [
        (Some(Cutoffs::of(&[("true", 0.5)])), None),
        (Some(Cutoffs::of(&[("true", real)])), Some(CALLER_CUT_OFF)),
        (None, Some(NO_CUT_OFF_KNOWN)),
    ] {
        served.cutoffs_now = cutoffs_now;
        put_in_force(vec![served.clone()]);
        let answers = answer("a_point", "a_point_v1", &state, &questions);
        let learned = answers
            .get("item_3")
            .ok_or_else(|| anyhow::anyhow!("no answer"))?;
        assert_eq!(learned.set_aside_by, set_aside_by);
        assert_eq!(learned.decides, set_aside_by.is_none());
        assert!(matches!(learned.answer, Answer::Noul { noul, .. } if noul == learned.confidence));
        versions.push(version("a_point", "a_point_v1"));
    }
    versions.dedup();
    assert_eq!(
        versions.len(),
        3,
        "an answer kept under other cut-offs is not used again"
    );
    Ok(())
}

#[test]
fn features_of_state_reads_numbers_names_words_and_the_item_asked_about() {
    let state = json!({
        "final_message": "All tests pass",
        "uncommitted_files": 0,
        "a_check_is_running": true,
        "done_when": null,
        "kind": "rule",
        "lessons": {"3302": {"uses": 3}, "3303": {"uses": 9}},
    });

    let numbers = features_of("lesson_3302", &state);

    assert_eq!(numbers["a_check_is_running"], 1.0);
    assert_eq!(numbers["done_when.missing"], 1.0);
    assert_eq!(numbers["kind=rule"], 1.0);
    assert_eq!(numbers["lessons.count"], 2_f64.ln_1p());
    assert_eq!(numbers["item.uses"], 3_f64.ln_1p());
    let words = numbers.as_object().into_iter().flat_map(|all| all.keys());
    assert_eq!(
        words
            .filter(|name| name.starts_with("final_message~"))
            .count(),
        3
    );
    assert_eq!(numbers, features_of("lesson_3302", &state));
}
