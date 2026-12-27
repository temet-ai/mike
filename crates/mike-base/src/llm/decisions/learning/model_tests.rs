use serde_json::json;

use super::case::{Inputs, Named};
use super::compare::{GroupSum, Pair, chance_of_as_many_wins, compare, interval};
use super::cutoffs::Cutoffs;
use super::model::{Input, Kind, Model, Told, scaled_inputs, shares};
use super::policy::Policy;

fn model() -> Model {
    Model {
        kind: Kind::YesNo,
        inputs: vec![Input {
            name: "age".to_owned(),
            always: true,
            low: 0.0,
            high: 10.0,
            spread: 1.0 / 3.0,
        }],
        answers: vec!["false".to_owned(), "true".to_owned()],
        weights: vec![vec![0.123_456_789_123]],
        base: vec![-1e-15],
        temperature: 1.1_f64.powi(7),
        decides_from: 0.7,
        cutoffs: Cutoffs::none_needed(),
    }
    .rounded()
}

#[test]
fn digest_is_the_same_after_storage_as_json() -> anyhow::Result<()> {
    let stored = serde_json::to_string(&serde_json::to_value(model())?)?;
    let read: Model = serde_json::from_str(&stored)?;
    assert_eq!(read.digest(), model().digest());
    Ok(())
}

#[test]
fn tell_without_an_input_that_was_always_there_gives_no_answer() {
    let inputs = |features| Inputs::of(&features);
    assert!(inputs(json!({"years": 4})).is_some_and(|i| model().tell(&i).is_none()));
    assert!(inputs(json!({"age": 4})).is_some_and(|i| model().tell(&i).is_some()));
}

#[test]
fn tell_input_beyond_what_training_saw_counts_as_the_furthest_seen() {
    let chance = |age: f64| {
        Inputs::of(&json!({"age": age}))
            .and_then(|inputs| model().tell(&inputs))
            .map(|told| told.confidence)
    };
    assert_eq!(chance(1e9), chance(10.0));
}

#[test]
fn fault_names_a_model_that_cannot_answer() {
    let mut broken = model();
    broken.weights[0].push(1.0);
    assert!(broken.fault().is_some());
    assert_eq!(model().fault(), None);
}

#[test]
fn decides_only_where_the_caller_would_act_on_the_real_chance() {
    let told = |answer: &str, confidence| Told {
        answer: answer.to_owned(),
        confidence,
        chances: Default::default(),
    };
    let mut cautious = model();
    cautious.decides_from = 0.0;
    cautious.cutoffs = Cutoffs::of(&[("true", 0.3), ("false", 0.7)]);
    assert!(cautious.decides(&told("true", 0.55)));
    assert!(!cautious.decides(&told("false", 0.6)));
    assert!(!cautious.decides(&told("false", 0.7)));
    assert!(cautious.decides(&told("false", 0.71)));
    cautious.cutoffs = Cutoffs::of(&[("true", 0.3)]);
    assert!(!cautious.decides(&told("false", 1.0)), "nobody stated it");
    cautious.cutoffs = Cutoffs::of(&[("true", 1.0)]);
    assert!(cautious.fault().is_some());
}

#[test]
fn compare_counts_missing_pairs_apart_and_weighs_costs() {
    let pair = |group, target: &str, before: Option<&str>, after: Option<&str>| Pair {
        group,
        target: target.to_owned(),
        kind: target.to_owned(),
        before: before.map(str::to_owned),
        after: after.map(str::to_owned),
    };
    let pairs = [
        pair(1, "true", Some("false"), Some("true")),
        pair(2, "false", Some("false"), Some("true")),
        pair(3, "false", Some("false"), Some("false")),
        pair(4, "false", None, Some("false")),
    ];

    let found = compare(&pairs, &[("true".to_owned(), 4.0)].into(), 0.05, 1);

    assert_eq!(
        (found.wins, found.losses, found.ties, found.missing),
        (1, 1, 1, 1)
    );
    assert!((found.gain - 1.0).abs() < 1e-9);
    let protecting = |protected: Option<Vec<String>>| Policy {
        protected,
        ..Policy::default()
    };
    assert_eq!(found.worse_answers(&protecting(None)), ["false"]);
    let only_yes = protecting(Some(vec!["true".to_owned()]));
    assert!(found.worse_answers(&only_yes).is_empty());
    assert!((Policy::default().may_lose("false", 100) - 2.0).abs() < 1e-9);
    assert!(only_yes.may_lose("true", 100).abs() < 1e-9);
}

#[test]
fn chance_of_as_many_wins_matches_the_binomial() {
    assert!((chance_of_as_many_wins(5, 0) - 1.0 / 32.0).abs() < 1e-9);
    assert!((chance_of_as_many_wins(4, 1) - 6.0 / 32.0).abs() < 1e-9);
    assert!((chance_of_as_many_wins(2, 2) - 1.0).abs() < 1e-9);
}

#[test]
fn interval_of_equal_groups_is_that_value_and_of_few_groups_is_wide() {
    let group = |sum| GroupSum { sum, cases: 1 };
    assert_eq!(interval(&vec![group(0.5); 40], 0.05, 3), (0.5, 0.5));
    let mixed: Vec<GroupSum> = (0..10).map(|n| group(f64::from(n % 2))).collect();
    let (low, high) = interval(&mixed, 0.05, 3);
    assert!(low < 0.3 && high > 0.7);
}

#[test]
fn calibration_chances_match_the_served_answers_at_each_temperature() -> anyhow::Result<()> {
    let plain = json!({"age": 1.75});
    let options = json!({"opt/a/age": 7.0, "opt/b/age": 0.1, "opt/c/age": 3.5});
    for kind in [Kind::YesNo, Kind::Fixed, Kind::Ranked] {
        let mut model = model();
        model.kind = kind;
        model.temperature = 1.0;
        if kind == Kind::Fixed {
            model.answers = ["a", "b", "c"].map(str::to_owned).into();
            model.weights = vec![vec![3.0], vec![-0.6], vec![1.0]];
            model.base = vec![-2.0, 10.0, 1.0];
        }
        let features = if kind == Kind::Ranked {
            &options
        } else {
            &plain
        };
        let inputs = Inputs::of(features).ok_or_else(|| anyhow::anyhow!("invalid inputs"))?;
        assert!(model.calibration_scores(&inputs, "missing").is_none());
        let told = model
            .tell(&inputs)
            .ok_or_else(|| anyhow::anyhow!("no answer"))?;
        for target in told.chances.keys() {
            model.temperature = 1.0;
            let scores = model
                .calibration_scores(&inputs, target)
                .ok_or_else(|| anyhow::anyhow!("missing target {target}"))?;
            for step in -10..=20 {
                model.temperature = 1.1_f64.powi(step);
                let served = model
                    .tell(&inputs)
                    .ok_or_else(|| anyhow::anyhow!("no answer"))?;
                assert_eq!(
                    scores.chance(model.temperature).to_bits(),
                    served.chances[target].to_bits()
                );
            }
        }
    }
    Ok(())
}

fn compare_with_lookups(reader: &Model, named: &Named) {
    let mut any = false;
    let mut required = true;
    let mut sum = -0.0;
    let found: Vec<_> = scaled_inputs(&reader.inputs, named).collect();
    assert_eq!(found.len(), reader.inputs.len());
    for (i, input) in reader.inputs.iter().enumerate() {
        let present = named.contains_key(&input.name);
        let value = input.scaled(named);
        any |= present;
        required &= present || !input.always;
        assert_eq!(found[i].0, present);
        assert_eq!(found[i].1.to_bits(), value.to_bits());
        sum += value * reader.weights[0][i];
    }
    let got = reader
        .tell(&Inputs::Plain(named.clone()))
        .map(|t| t.chances);
    let logit = (sum + reader.base[0]) / reader.temperature;
    let reference = shares(&[("false".to_owned(), 0.0), ("true".to_owned(), logit)]);
    assert_eq!(got, if any && required { reference } else { None });
}

#[test]
fn merge_matches_lookups_for_sparse_dense_and_legacy_columns() {
    let mut reader = model();
    reader.inputs = (0..16)
        .map(|i| Input {
            name: format!("ng2.role~{:02}", i / 2),
            always: i == 4,
            low: if i == 1 { 1.0 } else { -3.0 },
            high: if i == 15 { -1.0 } else { 6.0 },
            spread: 0.25 + f64::from(i),
        })
        .collect();
    reader.weights = vec![(0..16).map(|i| (f64::from(i) - 7.5) / 20.0).collect()];
    let values = |width: i32| -> Named {
        (0..width)
            .map(|i| (format!("ng2.role~{i:02}"), f64::from(i * i - 4)))
            .collect()
    };
    let sparse: Named = [
        ("before".to_owned(), -1.0),
        ("ng2.role~02".to_owned(), -0.0),
        ("ng2.role~02a".to_owned(), 0.3),
        ("ng2.role~04".to_owned(), 1.5),
    ]
    .into();
    for features in [&sparse, &values(0), &values(2), &values(8), &values(75)] {
        compare_with_lookups(&reader, features);
        reader.inputs.reverse();
        compare_with_lookups(&reader, features);
        reader.inputs.reverse();
    }
    reader.inputs[4].always = false;
    compare_with_lookups(&reader, &[("absent".to_owned(), 1.0)].into());
    reader.inputs.truncate(4);
    reader.weights[0].truncate(4);
    compare_with_lookups(&reader, &values(3));
}

#[test]
fn missing_required_column_withholds_the_whole_ranked_or_fixed_answer() {
    let mut reader = model();
    let empty = Named::new();
    let zero = Named::from([("age".to_owned(), 0.0)]);
    reader.kind = Kind::Ranked;
    let options =
        |other| Inputs::PerOption([("a".to_owned(), zero.clone()), ("b".to_owned(), other)].into());
    assert!(
        reader
            .tell(&Inputs::PerOption(Default::default()))
            .is_none()
    );
    assert!(reader.tell(&options(empty.clone())).is_none());
    assert_eq!(
        reader
            .tell(&options(zero.clone()))
            .map(|t| t.answer)
            .as_deref(),
        Some("a")
    );
    reader.kind = Kind::Fixed;
    reader.weights.push(vec![-2.0]);
    reader.base.push(1.0);
    assert!(reader.tell(&Inputs::Plain(empty)).is_none());
    assert_eq!(
        reader
            .tell(&Inputs::Plain(zero))
            .map(|t| t.answer)
            .as_deref(),
        Some("true")
    );
}
