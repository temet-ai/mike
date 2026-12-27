use std::collections::BTreeSet;

use anyhow::{Context, Result};
use serde_json::json;

use super::{Trial, ngram, present, without};
use crate::llm::decisions::learning::case::{Cases, Evidence, Inputs, cases_of};
use crate::llm::decisions::learning::made_up_cases::{day, evidence};
use crate::llm::decisions::learning::policy::Policy;
use crate::llm::decisions::learning::reading::Reader;
use crate::llm::decisions::learning::study::{Setting, study};

fn policy() -> Policy {
    Policy {
        min_class_examples: 4,
        min_test_groups: 6,
        ..Policy::default()
    }
}

fn settings(policy: &Policy) -> Setting<'_> {
    Setting {
        policy,
        reader: Reader::OneAnswer,
        in_force: None,
        looks: 0,
    }
}

fn example(id: i64, at: i64) -> Evidence {
    let yes = id % 2 == 0;
    let text = if yes { "ng2.reply~aa" } else { "ng3.reply~bb" };
    let features = json!({"other": (id / 2) % 2, (text): 1});
    evidence(id, day(at), features, &yes.to_string())
}

fn fixture() -> Cases {
    let mut rows: Vec<_> = (0..16).map(|id| example(id, 0)).collect();
    rows.extend((16..24).map(|id| example(id, 5)));
    rows.extend((24..32).map(|id| example(id, 8)));
    cases_of(&rows, &BTreeSet::new())
}

#[test]
fn calibration_selects_both_orders_and_held_out_reversal_only_changes_report() -> Result<()> {
    let mut cases = fixture();
    let policy = policy();
    let found = study(&cases, &settings(&policy)).context("no study")?;
    let report = &found.metrics["ngram_fit"];
    assert_eq!(report["selected"], true, "{report}");
    assert_eq!(report["train"]["groups_with_ngrams"], 16);
    assert_eq!(report["calibration"]["usable"]["with_ngrams"], 8);
    assert!(report["calibration"]["log_loss_gain"].as_f64() > Some(0.0));
    assert_eq!(report["held_out"]["with_ngrams"]["right"], 8);
    let model = found.model.context("no fit")?;
    assert_eq!(
        model
            .inputs
            .iter()
            .filter(|input| ngram(&input.name))
            .count(),
        2
    );
    for case in cases.usable.iter_mut().filter(|case| case.id >= 24) {
        case.target = (case.target != "true").to_string();
    }
    let changed = study(&cases, &settings(&policy)).context("no reversed study")?;
    assert_eq!(changed.model, Some(model));
    let after = &changed.metrics["ngram_fit"];
    assert_eq!(after["calibration"], report["calibration"]);
    assert_eq!(after["held_out"]["with_ngrams"]["right"], 0);
    Ok(())
}

#[test]
fn uninformative_ngrams_cannot_return_through_population_fit() -> Result<()> {
    let mut rows: Vec<_> = (0..56)
        .map(|id| {
            let when = if id < 36 {
                0
            } else if id < 48 {
                5
            } else {
                8
            };
            let mut row = example(id, when);
            row.features = json!({
                "signal": if id % 2 == 0 { 1 } else { -1 },
                "ng2.a~aa": (id / 2) % 2,
            });
            row.source = "turn_outcomes_v1".into();
            if (12..36).contains(&id) {
                row.source = "turn_receipts_v1".into();
                row.target = (row.target != "true").to_string();
            }
            row
        })
        .collect();
    for row in &mut rows {
        if row.decided_at == day(5) {
            row.features
                .as_object_mut()
                .context("inputs")?
                .remove("ng2.a~aa");
        }
    }
    let cases = cases_of(&rows, &BTreeSet::new());
    let found = study(&cases, &settings(&policy())).context("no study")?;
    let report = &found.metrics["ngram_fit"];
    assert_eq!(report["selected"], false);
    assert_eq!(report["reason"], "insufficient_calibration_ngrams");
    assert_eq!(found.metrics["population_fit"]["winner"], "focused");
    assert!(
        found
            .model
            .context("no model")?
            .inputs
            .iter()
            .all(|input| !ngram(&input.name))
    );
    Ok(())
}

#[test]
fn overlapping_families_and_unseen_columns_cannot_select_ngrams() -> Result<()> {
    let mut cases = fixture();
    let policy = policy();
    let setting = settings(&policy);
    let all: Vec<_> = cases.usable.iter().collect();
    let trial = Trial::choose(&all[..16], &all[8..16], &setting);
    assert_eq!(trial.report["reason"], "overlapping_groups");
    for case in &mut cases.usable[16..] {
        case.inputs = Inputs::of(&json!({"other": 1, "ng2.unseen": 1})).context("inputs")?;
    }
    let all: Vec<_> = cases.usable.iter().collect();
    let trial = Trial::choose(&all[..16], &all[16..24], &setting);
    assert_eq!(trial.report["reason"], "insufficient_usable_ngrams");
    assert!(!trial.selected);
    Ok(())
}

#[test]
fn ranked_ablation_removes_only_ngrams_from_every_option() -> Result<()> {
    let mut cases = fixture();
    let case = cases.usable.first_mut().context("no case")?;
    case.inputs = Inputs::of(&json!({
        "opt/a/ng2.x": 1, "opt/b/ng3.y": 1, "opt/b/other": 1,
        "plain": 2,
    }))
    .context("inputs")?;
    let ordinary = without(case);
    assert!(present(case, None));
    assert!(!present(&ordinary, None));
    let Inputs::PerOption(options) = ordinary.inputs else {
        anyhow::bail!("lost the options");
    };
    assert_eq!(options.len(), 2);
    assert_eq!(options["b"]["other"], 1.0);
    assert!(options.values().all(|named| named.contains_key("plain")));
    Ok(())
}

#[test]
fn calibration_rejects_both_negative_gain_and_a_new_forbidden_answer() -> Result<()> {
    let mut cases = fixture();
    let mut policy = policy();
    policy.never_wrongly.push("true".into());
    let setting = settings(&policy);
    let check = |cases: &Cases| {
        let rows: Vec<_> = cases.usable.iter().collect();
        Trial::choose(&rows[..16], &rows[16..24], &setting).report
    };
    cases.usable[16].target = "false".into();
    let forbidden = check(&cases);
    assert_eq!(forbidden["reason"], "calibration_regression", "{forbidden}");
    assert_eq!(forbidden["calibration"]["with_ngrams"]["forbidden"], 1);
    assert_eq!(forbidden["selected"], false);
    for case in &mut cases.usable[17..24] {
        case.target = (case.target != "true").to_string();
    }
    let reversed = check(&cases);
    assert_eq!(reversed["reason"], "no_calibration_gain", "{reversed}");
    assert_eq!(reversed["selected"], false);
    Ok(())
}
