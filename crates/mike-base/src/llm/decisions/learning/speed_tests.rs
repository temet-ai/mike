use super::gate::{Waiting, proven};
use super::*;
use crate::llm::decisions::learning::cutoffs::Cutoffs;
use crate::llm::decisions::learning::model::{Input, Kind, Model};
use crate::llm::decisions::point::noul;

fn row(index: u128) -> Live {
    Live {
        id: Uuid::from_u128(index),
        group_key: format!("group:{index}"),
        outcome: "answered".into(),
        took_ms: Some(200),
        deadline_ms: Some(600),
        effect_us: Some(220_000),
        prompt_ms: None,
        answers: None,
        state: Some(json!({"task":"work"})),
        features: Some(json!({"applies":{"x":1.0}})),
        questions: Some(json!({"applies":noul("Applies?", "yes", "no")})),
        timing: Some(
            json!({"remaining":1,"decided":0,"lookup_us":0,"fallback_us":180_000,"elapsed_us":190_000}),
        ),
        unconfirmed: false,
        joined: false,
        direct: false,
    }
}

fn trial(route: Route) -> Trial {
    Trial { micros: 100, route }
}

fn measured(mut change: impl FnMut(usize, &mut Live, &mut Trial)) -> Comparison {
    let mut samples = Measurements::default();
    for i in 0..100 {
        let mut row = row(i as u128);
        let mut pass = trial(Route::All);
        change(i, &mut row, &mut pass);
        samples.add(&row, Some(pass));
    }
    samples.finish("candidate".into(), 0).0
}

#[test]
fn savings_exclude_effect_time_and_full_fallback_keeps_the_call_cost() {
    let mut samples = Measurements::default();
    let row = row(1);
    samples.add(&row, Some(trial(Route::All)));
    samples.add(&row, Some(trial(Route::None)));
    assert_eq!(samples.before, [220_000, 220_000]);
    assert_eq!(samples.after, [40_100, 220_100]);
    let (report, _) = samples.finish("candidate".into(), 0);
    assert_eq!(report.groups, 1);
    assert_eq!(report.same_fallback, 1);
    assert!(!report.faster(&Policy::default()));
}

#[test]
fn speed_needs_comparable_calls_and_both_percentiles_even_when_most_fits_are_fast() {
    let policy = Policy::default();
    let good = measured(|_, _, _| {});
    assert!(good.faster(&policy));
    let tail = measured(|i, _, trial| {
        if i < 6 {
            trial.route = Route::None;
        }
    });
    assert!(!tail.faster(&policy));
    let no_median = measured(|i, row, trial| {
        if i < 60 {
            row.took_ms = Some(1);
            row.effect_us = Some(1000);
            trial.route = Route::None;
        }
    });
    assert!(!no_median.faster(&policy));
    let missing = measured(|i, row, _| {
        if i == 0 {
            row.timing = None
        }
    });
    assert_eq!(missing.missing, 1);
    assert!(!missing.faster(&policy));
    let not_delivered = measured(|i, row, _| row.unconfirmed = i == 0);
    assert!(!not_delivered.faster(&policy));
    let partial = measured(|i, _, trial| {
        if i == 0 {
            trial.route = Route::Partial
        }
    });
    assert_eq!(partial.changed_batch, 1);
    assert!(!partial.faster(&policy));
}

#[test]
fn timeout_and_new_deadline_miss_count_against_the_fit() {
    let report = measured(|i, row, trial| {
        if i < 6 {
            row.outcome = "timeout".into();
            row.took_ms = Some(600);
        } else if i == 6 {
            trial.route = Route::None;
            trial.micros = 1_001;
            row.took_ms = Some(599);
        }
    });
    assert_eq!(
        (report.calls, report.failures, report.timed_out),
        (100, 6, 6)
    );
    assert_eq!(report.newly_late, 1);
    assert!(!report.faster(&Policy::default()));
}

#[test]
fn the_same_lookup_does_not_add_latency_but_a_new_prompt_miss_counts() {
    let mut samples = Measurements::default();
    let mut row = row(1);
    row.prompt_ms = Some(600);
    if let Some(timing) = row.timing.as_mut() {
        timing["lookup_us"] = json!(100);
    }
    samples.add(&row, Some(trial(Route::None)));
    assert_eq!(samples.before, samples.after);
    assert_eq!(samples.report.newly_late, 0);
    samples.add(
        &row,
        Some(Trial {
            route: Route::None,
            micros: 200,
        }),
    );
    assert_eq!(samples.report.newly_late, 1);
}

#[test]
fn timed_trial_reuses_actual_questions_and_cannot_answer_a_different_axis() -> anyhow::Result<()> {
    let model = Model {
        kind: Kind::YesNo,
        inputs: vec![Input {
            name: "x".into(),
            always: true,
            low: 0.,
            high: 1.,
            spread: 1.,
        }],
        answers: vec!["false".into(), "true".into()],
        weights: vec![vec![1.0]],
        base: vec![2.0],
        temperature: 1.0,
        decides_from: 0.6,
        cutoffs: Cutoffs::none_needed(),
    };
    let candidate = Arc::new(Served {
        point: "speed_test".into(),
        variant: "only".into(),
        axis: "applies".into(),
        artifact_id: 7,
        whole_call: false,
        cutoffs_now: Some(Cutoffs::none_needed()),
        digest: model.digest(),
        model,
    });
    let mut row = row(1);
    let route = |row: &Live| measure(row, &candidate).map(|trial| trial.route);
    anyhow::ensure!(matches!(route(&row), Some(Route::All)));
    row.direct = true;
    anyhow::ensure!(matches!(route(&row), Some(Route::All)));
    row.direct = false;
    row.questions = Some(json!({"other":noul("Other?", "yes", "no")}));
    anyhow::ensure!(matches!(route(&row), Some(Route::None)));
    row.questions = Some(json!({
        "applies":noul("Applies?", "yes", "no"),"other":noul("Other?", "yes", "no")
    }));
    anyhow::ensure!(matches!(route(&row), Some(Route::Partial)));
    row.answers = Some(json!({
        "applies":{"type":"noul","noul":0.2},
        "other":{"type":"noul","noul":0.8}
    }));
    row.timing
        .as_mut()
        .ok_or_else(|| anyhow::anyhow!("timing"))?["remaining"] = json!(2);
    anyhow::ensure!(matches!(route(&row), Some(Route::Overlay)));
    row.questions = None;
    anyhow::ensure!(route(&row).is_none());
    Ok(())
}

#[test]
fn quality_and_speed_promotions_need_independent_timing_evidence() -> anyhow::Result<()> {
    use crate::llm::decisions::learning::case::{Inputs, cases_of};
    use crate::llm::decisions::learning::made_up_cases::yes_no;
    use crate::llm::decisions::learning::study::{Setting, study};
    let policy = Policy {
        speed_margin: Some(0.01),
        cutoffs: Some(sqlx::types::Json(Cutoffs::none_needed())),
        ..Policy::default()
    };
    let setting = Setting {
        reader: crate::llm::decisions::learning::reading::Reader::OneAnswer,
        policy: &policy,
        in_force: None,
        looks: 0,
    };
    let mut rows = yes_no(600, 0.6);
    let train = |rows: &[_]| {
        study(&cases_of(rows, &Default::default()), &setting)
            .ok_or_else(|| anyhow::anyhow!("nothing to study"))
    };
    let first = train(&rows)?;
    assert_eq!(first.decision, Decision::Better);
    check_quality_gate(&first, &policy)?;
    let model = first.model.ok_or_else(|| anyhow::anyhow!("no fit"))?;
    for row in &mut rows {
        row.incumbent = Inputs::of(&row.features)
            .and_then(|inputs| model.tell(&inputs))
            .map(|answer| answer.answer);
    }
    let mut checked = train(&rows)?;
    assert_eq!(checked.decision, Decision::Kept);
    assert_eq!(checked.metrics["try_speed"], true, "{}", checked.reason);
    assert!(!proven(&checked, &policy));
    let mut samples = Measurements::default();
    for index in 1..=40 {
        samples.add(&row(index), Some(trial(Route::All)));
    }
    let (report, attempts) = samples.finish(model.digest(), 0);
    checked.metrics["speed"] = json!(report);
    checked.metrics["speed_revision"] = json!("test revision");
    checked.metrics["speed_attempts"] = json!(attempts);
    assert!(proven(&checked, &policy), "{}", checked.metrics);
    assert!(!proven(
        &checked,
        &Policy {
            speed_margin: None,
            ..policy.clone()
        }
    ));
    checked.metrics["speed_attempts"][0] = json!(attempts[1]);
    assert!(!proven(&checked, &policy));
    Ok(())
}

fn check_quality_gate(first: &Study, policy: &Policy) -> anyhow::Result<()> {
    let asked = Asked {
        point: "test".into(),
        variant: "v1".into(),
        axis: "applies".into(),
        newest_example: 1,
    };
    let host = Some(Uuid::from_u128(42));
    let mut study = first.clone();
    assert!(!approved(&asked, host, &study, policy));
    let mut samples = Measurements::default();
    let mut rows = Vec::new();
    for index in 1..=30 {
        let mut call = row(index);
        call.timing = Some(json!({
            "remaining":0, "decided":1, "lookup_us":90, "fallback_us":0, "elapsed_us":100
        }));
        samples.add(&call, Some(trial(Route::All)));
        rows.push(call);
    }
    let model = study
        .model
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("no model"))?;
    let (report, attempts) = samples.finish(model.digest(), 0);
    assert!(
        !report.faster(policy),
        "no speed advantage over the old fit"
    );
    study.metrics["speed"] = json!(report);
    study.metrics["speed_attempts"] = json!(attempts);
    let mut unversioned = study.clone();
    gate::decide(&asked, host, &mut unversioned, policy, &report, &rows);
    assert_eq!(unversioned.decision, Decision::Kept);
    assert!(unversioned.metrics["timing_wait"].is_object());

    study.metrics["speed_revision"] = json!("serving revision");
    gate::decide(&asked, host, &mut study, policy, &report, &rows);
    assert_eq!(study.decision, Decision::Better);
    assert!(approved(&asked, host, &study, policy));
    assert!(!approved(&asked, None, &study, policy));
    assert!(!approved(&asked, Some(Uuid::nil()), &study, policy));
    for (key, value) in [
        ("fitted_groups", json!(29)),
        ("missing", json!(1)),
        ("changed_batch", json!(1)),
        ("unconfirmed", json!(1)),
        ("newly_late", json!(1)),
        ("missed_deadline", json!(1)),
        ("with_fit", Value::Null),
        ("before", Value::Null),
        ("fit_only", Value::Null),
        ("fit_only", json!({"median_us":200,"p95_us":5001})),
        ("with_fit", json!({"median_us":220000,"p95_us":230000})),
    ] {
        let mut invalid = study.clone();
        invalid.metrics["speed"][key] = value;
        assert!(!approved(&asked, host, &invalid, policy), "{key}");
    }
    study.metrics["lost_answers"] = json!(1);
    assert!(!approved(&asked, host, &study, policy));
    Ok(())
}

#[test]
fn changed_residuals_and_fallback_only_cannot_prove_quality_latency() {
    let policy = Policy::default();
    let changed = measured(|_, _, trial| trial.route = Route::Partial);
    assert_eq!(changed.changed_batch, changed.calls);
    assert!(!changed.representative(&policy));
    let fallback_only = measured(|_, _, trial| trial.route = Route::None);
    assert_eq!(fallback_only.same_fallback, fallback_only.calls);
    assert!(!fallback_only.representative(&policy));
    let new_fallback = measured(|_, row, trial| {
        row.timing = Some(json!({
            "remaining":0, "decided":1, "lookup_us":50, "fallback_us":0, "elapsed_us":100
        }));
        trial.route = Route::None;
    });
    assert_eq!(new_fallback.changed_batch, new_fallback.calls);
    assert!(!new_fallback.representative(&policy));
    let missing = measured(|_, row, _| row.timing = None);
    assert_eq!(missing.missing, missing.calls);
    assert!(!missing.representative(&policy));
}

#[test]
fn an_unchanged_sample_waits_for_a_new_call_or_its_receipt() {
    let mut rows: Vec<_> = (1..=30).map(row).collect();
    rows[0].unconfirmed = true;
    let waiting = Waiting::for_calls(&rows, &Policy::default());
    assert!(!waiting.fresh(&rows));
    rows[0].unconfirmed = false;
    assert!(waiting.fresh(&rows));
    let waiting = Waiting::for_calls(&rows, &Policy::default());
    assert!(!waiting.fresh(&rows));
    rows.push(row(31));
    assert!(waiting.fresh(&rows));
    let waiting = Waiting::for_calls(&rows, &Policy::default());
    assert!(!waiting.fresh(&rows[1..]));
}

#[test]
fn partial_fit_keeps_the_entire_measured_call_and_must_not_miss_a_deadline() {
    let policy = Policy::default();
    let mixed = measured(|_, row, trial| {
        trial.route = Route::Overlay;
        row.questions = Some(json!({"applies":{}, "other":{}}));
        row.timing = Some(json!({
            "full_fallback":true, "remaining":2, "decided":1, "lookup_us":10,
            "fallback_us":180000, "elapsed_us":190000
        }));
    });
    assert_eq!(mixed.overlaid, 100);
    assert_eq!(mixed.fully_fitted, 0);
    assert!(mixed.representative(&policy));
    assert!(!mixed.faster(&policy));
    assert_eq!(mixed.with_fit.map(|times| times.p95_us), Some(220_090));
    let late = measured(|_, row, trial| {
        trial.route = Route::Overlay;
        row.took_ms = Some(599);
        trial.micros = 1_001;
    });
    assert_eq!(late.newly_late, 100);
    let changed = measured(|_, row, trial| {
        trial.route = Route::Overlay;
        row.questions = Some(json!({"applies":{}, "other":{}}));
        row.timing = Some(json!({
            "remaining":1, "decided":1, "lookup_us":10,
            "fallback_us":180000, "elapsed_us":190000
        }));
    });
    assert!(!changed.representative(&policy));
}

#[test]
fn only_measured_direct_calls_can_have_no_deadline() {
    let policy = Policy::default();
    let rule = |row: &mut Live| {
        row.direct = true;
        row.took_ms = Some(0);
        row.deadline_ms = None;
        row.effect_us = Some(8);
        row.timing = Some(json!({
            "remaining":1, "decided":0, "lookup_us":2, "fallback_us":1, "elapsed_us":3
        }));
    };
    let report = measured(|_, row, pass| {
        rule(row);
        pass.micros = 1;
    });
    assert!(report.representative(&policy));
    assert!(!report.faster(&policy));
    assert_eq!(report.saving_low_us, Some(0.0));
    assert_eq!(report.with_fit.map(|p| p.p95_us), Some(8));
    let no_measurement = measured(|_, row, _| {
        rule(row);
        row.timing = None;
    });
    assert!(!no_measurement.representative(&policy));
    let model = measured(|_, row, _| {
        rule(row);
        row.direct = false;
    });
    assert!(!model.representative(&policy));
}

pub(in crate::llm::decisions::learning) async fn check_rule_revision(
    persist: &PersistHandle,
) -> anyhow::Result<()> {
    let asked = Asked {
        point: "search_grade".into(),
        variant: "search_grade_v1".into(),
        axis: "used_result".into(),
        newest_example: 0,
    };
    let overlay = SettingsOverlay::default();
    let rule = revision(&asked, &overlay).ok_or_else(|| anyhow::anyhow!("no rule revision"))?;
    assert!(rule.starts_with("rule/default@"));
    let sibling = Asked {
        axis: "relevant".into(),
        ..asked.clone()
    };
    assert_ne!(revision(&sibling, &overlay).as_ref(), Some(&rule));
    let questions = json!({"used_result":noul("Used?", "yes", "no")});
    sqlx::query(include_str!("sql/direct_for_tests.sql"))
        .bind(&asked.point)
        .bind(&asked.variant)
        .bind(&asked.axis)
        .bind(&questions)
        .bind(&rule)
        .bind(persist.host_machine())
        .execute(persist.pool())
        .await?;
    let rows = gate::sample(persist, &asked, Some(&rule), false).await?;
    check_rule_rows(&rows, &questions)?;
    assert!(
        gate::sample(persist, &asked, Some("old"), false)
            .await?
            .is_empty()
    );
    let ids = gate::sample(persist, &asked, Some(&rule), true).await?;
    assert_eq!(ids.len(), rows.len());
    assert!(
        ids.iter()
            .all(|row| row.questions.is_none() && row.state.is_none())
    );
    Ok(())
}

fn check_rule_rows(rows: &[Live], questions: &Value) -> anyhow::Result<()> {
    assert_eq!(rows.len(), 3);
    for row in rows {
        assert!(row.direct && !row.unconfirmed);
        assert_eq!(row.deadline_ms, None);
        assert_eq!(row.effect_us, Some(8));
        assert_eq!(row.questions.as_ref(), Some(questions));
        assert_eq!(row.state, Some(json!({"task":"work"})));
        let times = match row.group_key.as_str() {
            "default" => Some((2, 1)),
            "fit" => Some((0, 2)),
            "missing" => None,
            other => anyhow::bail!("unexpected timing from {other}"),
        };
        assert_eq!(comparable(row), times);
    }
    Ok(())
}

#[test]
fn replacing_a_fit_still_pays_for_reading_the_context() {
    let mut call = row(1);
    call.deadline_ms = Some(5);
    call.took_ms = Some(4);
    call.effect_us = Some(4_000);
    call.timing = Some(json!({
        "remaining":0, "decided":1, "lookup_us":100, "fallback_us":0, "elapsed_us":4000
    }));
    let mut samples = Measurements::default();
    samples.add(
        &call,
        Some(Trial {
            micros: 1_100,
            route: Route::All,
        }),
    );
    assert_eq!(samples.before, [4_000]);
    assert_eq!(samples.after, [5_000]);
    assert_eq!(samples.report.newly_late, 1);
}
