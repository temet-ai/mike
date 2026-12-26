use super::*;

fn asked(family_id: i64, decision: &str) -> Opportunity {
    Opportunity {
        family_id,
        lesson_id: 7,
        decision: decision.to_owned(),
        revision: Some("first".to_owned()),
        project: Some("/project".to_owned()),
        model: Some("model-a".to_owned()),
        turn_id: Some(family_id),
        given_in_time: decision != "hold",
        ..Opportunity::default()
    }
}

fn with_reaction(opportunity: Opportunity, reaction: &str) -> Opportunity {
    Opportunity {
        reaction: Some(reaction.to_owned()),
        ..opportunity
    }
}

fn with_verdict(opportunity: Opportunity, verdict: &str) -> Opportunity {
    Opportunity {
        use_verdict: Some(verdict.to_owned()),
        ..opportunity
    }
}

fn only_group(opportunities: &[Opportunity]) -> Group {
    let (_, mut groups) = compare(opportunities);
    assert_eq!(groups.len(), 1, "{groups:?}");
    groups.remove(0)
}

#[test]
fn place_follows_the_decision_only_when_delivery_agrees_with_it() {
    let late = |decision| Opportunity {
        given_in_time: false,
        ..asked(1, decision)
    };
    assert_eq!(asked(1, "keep").place(), Place::In(Arm::Supplied));
    assert_eq!(asked(1, "let_through").place(), Place::In(Arm::LetThrough));
    assert_eq!(asked(1, "hold").place(), Place::In(Arm::Quiet));
    assert_eq!(late("keep").place(), Place::NotDelivered);
    assert_eq!(late("let_through").place(), Place::NotDelivered);
    let arrived = Opportunity {
        given_in_time: true,
        ..asked(1, "hold")
    };
    assert_eq!(arrived.place(), Place::ReachedAnyway);
    let had_it = Opportunity {
        already_there: true,
        ..asked(1, "hold")
    };
    assert_eq!(had_it.place(), Place::AlreadyThere);
    let unlinked = Opportunity {
        turn_id: None,
        ..asked(1, "hold")
    };
    assert_eq!(unlinked.place(), Place::NoTurn);
}

#[test]
fn compare_counts_a_family_once_however_often_it_was_asked() {
    let group = only_group(&[
        with_reaction(asked(1, "keep"), "accepted"),
        with_reaction(asked(1, "keep"), "corrected"),
        asked(2, "hold"),
        asked(2, "hold"),
    ]);
    assert_eq!((group.supplied.tasks, group.quiet.tasks), (1, 1));
    assert_eq!(group.supplied.reaction.accepted, 1);
    assert_eq!(group.supplied.reaction.corrected, 0);
}

#[test]
fn compare_accounts_for_every_task_it_leaves_out() {
    let other_model = |family| Opportunity {
        model: Some("model-b".to_owned()),
        ..asked(family, "hold")
    };
    let reworded = |family| Opportunity {
        revision: Some("second".to_owned()),
        ..asked(family, "hold")
    };
    let (tasks, groups) = compare(&[
        asked(1, "keep"),
        asked(2, "hold"),
        asked(3, "keep"),
        asked(3, "hold"),
        other_model(4),
        reworded(5),
        Opportunity {
            already_there: true,
            ..asked(6, "hold")
        },
        Opportunity {
            given_in_time: false,
            ..asked(7, "keep")
        },
        Opportunity {
            given_in_time: true,
            ..asked(8, "hold")
        },
        Opportunity {
            turn_id: None,
            ..asked(9, "keep")
        },
    ]);
    assert_eq!(groups.len(), 1);
    assert_eq!(
        tasks,
        Tasks {
            opportunities: 10,
            tasks: 9,
            compared: 2,
            only_one_side: 2,
            given_and_held_back: 1,
            already_there: 1,
            not_delivered: 1,
            reached_anyway: 1,
            no_turn: 1,
        }
    );
}

#[test]
fn usage_keeps_followed_and_corrected_apart_and_leaves_our_own_verdicts_unknown() {
    let ours = Opportunity {
        use_verdict_is_ours: true,
        ..with_verdict(asked(5, "keep"), "used")
    };
    let group = only_group(&[
        with_verdict(asked(1, "keep"), "used"),
        with_verdict(asked(2, "keep"), "came_back"),
        with_verdict(asked(3, "keep"), "corrected_anyway"),
        with_verdict(asked(4, "keep"), "not_applicable"),
        ours,
        asked(6, "keep"),
        asked(7, "hold"),
    ]);
    assert_eq!(
        group.supplied.usage,
        Some(Usage {
            followed: 2,
            followed_then_corrected: 1,
            not_followed: 1,
            not_followed_then_corrected: 1,
            did_not_apply: 1,
            unknown: 2,
            own_verdicts_left_out: 1,
        })
    );
    assert_eq!(group.quiet.usage, None);
}

#[test]
fn reactions_that_are_ours_stale_or_missing_are_unknown() {
    let ours = Opportunity {
        reaction_is_ours: true,
        ..with_reaction(asked(2, "hold"), "corrected")
    };
    let stale = Opportunity {
        reaction_is_stale: true,
        ..with_reaction(asked(3, "hold"), "accepted")
    };
    let group = only_group(&[
        asked(1, "keep"),
        ours,
        stale,
        with_reaction(asked(4, "hold"), "no_response"),
        with_reaction(asked(5, "hold"), "redirected"),
    ]);
    assert_eq!(
        group.quiet.reaction,
        Reactions {
            redirected: 1,
            unknown: 3,
            own_verdicts_left_out: 1,
            ..Reactions::default()
        }
    );
    assert_eq!(group.supplied.reaction.unknown, 1);
}

#[test]
fn figures_take_medians_over_the_turns_that_recorded_a_value() {
    let spent = |family, tokens| Opportunity {
        output_tokens: tokens,
        check_after_last_change: tokens.map(|tokens| tokens % 2),
        ..asked(family, "hold")
    };
    let group = only_group(&[
        asked(1, "keep"),
        spent(2, Some(10)),
        spent(3, Some(41)),
        spent(4, None),
    ]);
    assert_eq!(group.quiet.whole_turn_medians.output_tokens, Some(25.5));
    assert_eq!(group.supplied.whole_turn_medians.output_tokens, None);
    assert_eq!(
        group.quiet.check_after_last_change,
        Proof {
            passed: 1,
            failed: 1,
            unknown: 1,
        }
    );
}

#[test]
fn reading_states_a_difference_only_with_enough_known_outcomes_on_both_sides() {
    assert_eq!(
        reading((1, READ_POINT_N), (9, READ_POINT_N - 1)),
        Reading::TooFew {
            given_known: READ_POINT_N,
            quiet_known: READ_POINT_N - 1,
            needed_on_each_side: READ_POINT_N,
        }
    );
    let Reading::Measured {
        given_minus_quiet,
        low,
        high,
    } = reading((5, READ_POINT_N), (10, READ_POINT_N))
    else {
        panic!("twenty known outcomes on each side are enough");
    };
    assert!((given_minus_quiet + 0.25).abs() < 1e-9);
    assert!(low < given_minus_quiet && given_minus_quiet < high);
}

#[test]
fn differences_leave_out_a_lesson_let_through_and_keep_its_counts() {
    let known = |first: i64, decision: &'static str| {
        (first..first + READ_POINT_N)
            .map(move |family| with_reaction(asked(family, decision), "accepted"))
    };
    let mut tasks: Vec<Opportunity> = known(100, "let_through")
        .chain(known(200, "hold"))
        .collect();
    let group = only_group(&tasks);
    assert_eq!(group.let_through.reaction.accepted, READ_POINT_N);
    assert!(group.differences.is_empty(), "{:?}", group.differences);

    tasks.push(asked(1, "keep"));
    let given: Vec<Arm> = only_group(&tasks)
        .differences
        .iter()
        .map(|difference| difference.given)
        .collect();
    assert_eq!(given, [Arm::Supplied, Arm::Supplied]);
}
