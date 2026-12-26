use super::*;

const PRIORS: Priors = Priors {
    person: Rates {
        applicable: 0.4,
        used: 0.3,
    },
    program: Rates {
        applicable: 0.2,
        used: 0.5,
    },
};

fn at(name: &str) -> usize {
    FEATURES
        .iter()
        .position(|feature| *feature == name)
        .unwrap_or(INPUTS)
}

fn with_record(judged: i64, applicable: i64, used: i64) -> SelectionInputs {
    SelectionInputs {
        record: UseRecord {
            judged,
            applicable,
            told: applicable,
            used,
        },
        ..SelectionInputs::default()
    }
}

fn model(cuts: Cuts) -> SelectionModel {
    let mut applicable = vec![0.0; INPUTS];
    applicable[at("applicable_shift")] = 1.0;
    SelectionModel::new(applicable, None, PRIORS, cuts)
}

#[test]
fn a_lesson_without_a_record_stands_at_the_rate_of_its_role() {
    for program in [false, true] {
        let inputs = SelectionInputs {
            program,
            ..SelectionInputs::default()
        };
        let values = inputs.values(&PRIORS);
        assert!(values[at("used_shift")].abs() < 1e-12);
        assert!(values[at("applicable_shift")].abs() < 1e-12);
    }
}

#[test]
fn a_record_moves_the_shift_from_the_prior_and_more_sessions_move_it_further() {
    let shift = |n: i64| with_record(n, n, 0).values(&PRIORS)[at("used_shift")];
    assert!(shift(2) < 0.0);
    assert!(shift(12) < shift(2));
    assert!(with_record(4, 4, 4).values(&PRIORS)[at("used_shift")] > 0.0);
}

#[test]
fn six_judged_sessions_make_a_lesson_warm_and_five_do_not() {
    let hold_warm = Cuts {
        warm: Cut {
            hold_below: Some(0.99),
            keep: None,
        },
        cold: Cut::default(),
    };
    let model = model(hold_warm);
    assert_eq!(model.judge(&with_record(5, 5, 0)).1, SelectionCall::Ask);
    assert_eq!(model.judge(&with_record(6, 6, 0)).1, SelectionCall::Hold);
}

fn weight(judged: i64, applicable: i64, (told, used): (i64, i64)) -> f64 {
    let record = UseRecord {
        judged,
        applicable,
        told,
        used,
    };
    record.match_weight()
}

#[test]
fn the_rank_moves_with_how_often_a_lesson_applied_and_not_with_use_that_only_shows_one_way() {
    assert!((weight(0, 0, (0, 0)) - 1.0).abs() < 1e-12);
    assert!(weight(8, 7, (0, 0)) > 1.5 && weight(8, 1, (0, 0)) < 0.5);
    assert!((weight(0, 0, (9, 9)) - 1.0).abs() < 1e-12);
    assert!((weight(8, 7, (7, 7)) - weight(8, 7, (0, 0))).abs() < 1e-12);
}

#[test]
fn a_lesson_that_sessions_ignored_sinks_the_more_often_they_did() {
    let ignored = |times: i64| weight(20, 20, (20, 20 - times));
    assert!(ignored(0) > 1.9);
    assert!(ignored(20) < 0.1);
    let falling = [0, 1, 5, 12, 20].map(ignored);
    assert!(falling.windows(2).all(|two| two[1] < two[0]), "{falling:?}");
    assert!(
        weight(0, 0, (4, 0)) < 0.2,
        "also where applying cannot be shown"
    );
}

#[test]
fn a_cut_holds_below_keeps_from_and_asks_between() {
    let cut = Cut {
        hold_below: Some(0.1),
        keep: Some(Keep {
            from: 0.6,
            ..Keep::default()
        }),
    };
    let calls = [0.05, 0.1, 0.59, 0.6].map(|applicable| cut.call(applicable));
    assert_eq!(
        calls,
        [
            SelectionCall::Hold,
            SelectionCall::Ask,
            SelectionCall::Ask,
            SelectionCall::Keep
        ]
    );
    assert_eq!(Cut::default().call(0.0), SelectionCall::Ask);
}

#[test]
fn a_model_fitted_on_other_features_is_not_read() {
    let mut other = model(Cuts::default());
    assert!(other.reads_these_features());
    other.features.swap(1, 2);
    assert!(!other.reads_these_features());
    let short = SelectionModel::new(vec![0.0; 3], None, PRIORS, Cuts::default());
    assert!(!short.reads_these_features());
    let short_use = SelectionModel::new(
        vec![0.0; INPUTS],
        Some(vec![0.0; 3]),
        PRIORS,
        Cuts::default(),
    );
    assert!(!short_use.reads_these_features());
}

#[test]
fn inputs_written_as_flat_numbers_read_back_the_same() {
    let seen = SelectionInputs {
        prompt_match: Some(0.0),
        recent_match: None,
        situation: Some(-0.2),
        names_match: 0.5,
        words_match: 0.25,
        kind: LessonKind::Warning,
        situational: true,
        program: true,
        chars: 412,
        ..with_record(9, 7, 3)
    };
    assert_eq!(SelectionInputs::from_flat(&seen.flat()), Some(seen));
    let all_numbers = seen
        .flat()
        .as_object()
        .is_some_and(|flat| flat.values().all(serde_json::Value::is_number));
    assert!(all_numbers);
    assert_eq!(SelectionInputs::from_flat(&serde_json::json!({})), None);
}

#[test]
fn the_share_of_a_lesson_is_its_own_record_pulled_towards_what_is_usual_for_the_role() {
    let priors = Priors {
        person: Rates {
            applicable: 0.2,
            used: 0.5,
        },
        program: Rates {
            applicable: 0.6,
            used: 0.5,
        },
    };
    let share = SelectionModel::share_of_each_lesson(None, priors);
    let chance = |judged, applicable, program| {
        let inputs = SelectionInputs {
            program,
            prompt_match: Some(0.9),
            ..with_record(judged, applicable, 0)
        };
        share.chances(&inputs).applicable
    };
    let near = |found: f64, wanted: f64| assert!((found - wanted).abs() < 1e-9, "{found}");
    near(chance(6, 6, false), (6.0 + 4.0 * 0.2) / 10.0);
    near(chance(6, 0, true), (4.0 * 0.6) / 10.0);
    near(chance(0, 0, false), 0.2);
}

#[test]
fn the_share_decides_nothing_about_a_lesson_without_a_settled_case() {
    let hold_all = Cut {
        hold_below: Some(1.0),
        keep: None,
    };
    let cuts = Cuts {
        warm: hold_all,
        cold: hold_all,
    };
    let share = SelectionModel {
        cuts,
        ..SelectionModel::share_of_each_lesson(None, PRIORS)
    };
    let all = SelectionModel {
        kind: ModelKind::AllInputs,
        ..share.clone()
    };
    let call = |model: &SelectionModel, judged| model.judge(&with_record(judged, 0, 0)).1;
    assert_eq!(call(&share, 0), SelectionCall::Ask);
    assert_eq!(call(&share, 1), SelectionCall::Hold);
    assert_eq!(call(&all, 0), SelectionCall::Hold);
}

#[test]
fn a_model_stored_without_a_kind_reads_every_input() {
    let mut stored = serde_json::to_value(SelectionModel::share_of_each_lesson(None, PRIORS))
        .unwrap_or_default();
    assert_eq!(stored["kind"], "share_of_each_lesson");
    if let Some(stored) = stored.as_object_mut() {
        stored.remove("kind");
    }
    let read: Option<SelectionModel> = serde_json::from_value(stored).ok();
    assert_eq!(read.map(|model| model.kind), Some(ModelKind::AllInputs));
}

#[test]
fn without_evidence_of_use_the_chance_of_use_is_unknown_and_the_call_rests_on_applying() {
    let hold_all = Cut {
        hold_below: Some(1.0),
        keep: None,
    };
    let cuts = Cuts {
        warm: hold_all,
        cold: hold_all,
    };
    let unknown = model(cuts);
    let known = SelectionModel {
        used: Some(vec![0.0; INPUTS]),
        ..unknown.clone()
    };
    let inputs = with_record(8, 4, 0);
    let (chances, call) = unknown.judge(&inputs);
    assert_eq!((chances.useful, call), (None, SelectionCall::Hold));
    let (with_use, same_call) = known.judge(&inputs);
    assert_eq!((with_use.applicable, same_call), (chances.applicable, call));
    assert_eq!(with_use.useful, Some(chances.applicable * 0.5));
}
