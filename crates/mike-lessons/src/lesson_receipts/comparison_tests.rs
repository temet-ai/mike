use super::{Finding, Unit, compare};

fn unit(session: &str, chance: f64, drawn: bool, value: Option<bool>) -> Unit {
    Unit {
        session: session.to_owned(),
        chance,
        drawn,
        value,
    }
}

fn near(found: Option<f64>, wanted: f64) -> bool {
    found.is_some_and(|found| (found - wanted).abs() < 1e-3)
}

#[test]
fn compare_at_even_chances_is_the_plain_difference() {
    let yes = [true, true, false, true, false, true, false, false];
    let units: Vec<Unit> = yes
        .iter()
        .enumerate()
        .map(|(at, value)| unit(&format!("s{at}"), 0.5, at < 4, Some(*value)))
        .collect();
    let found = compare(&units);
    assert!(near(found.difference, 0.5));
    assert!(near(found.low, -0.1416) && near(found.high, 1.1416));
    assert_eq!((found.sent.yes, found.kept_back.yes), (3, 1));
    assert_eq!(found.finding, Finding::TooFewSessions);
}

#[test]
fn compare_weighs_each_draw_by_its_own_chance() {
    let units = [
        unit("a", 0.05, true, Some(true)),
        unit("b", 0.2, true, Some(false)),
        unit("c", 0.05, false, Some(false)),
        unit("d", 0.2, false, Some(true)),
    ];
    let found = compare(&units);
    assert!(near(found.sent.rate, 0.8), "20 of a weight of 25");
    assert!(near(found.kept_back.rate, 0.542_9));
    assert!(near(Some(found.sent.largest_weight_share), 0.8));
    assert!(found.sent.effective_size < 1.5);
}

#[test]
fn compare_leaves_an_unknown_outcome_out_and_keeps_it_in_its_group() {
    let units = [
        unit("a", 0.5, true, Some(true)),
        unit("b", 0.5, true, None),
        unit("c", 0.5, false, Some(false)),
        unit("d", 0.5, false, Some(false)),
    ];
    let found = compare(&units);
    assert_eq!((found.sent.assigned, found.sent.measured), (2, 1));
    assert!(near(found.sent.rate, 1.0));
    assert!(found.uneven_loss, "half of one group is unknown");
}

#[test]
fn compare_with_one_group_empty_shows_no_difference() {
    let units = [unit("a", 0.05, true, Some(true))];
    let found = compare(&units);
    assert_eq!((found.difference, found.low), (None, None));
    assert_eq!(found.finding, Finding::TooFewSessions);
    assert_eq!(compare(&[]).sent.assigned, 0);
}

#[test]
fn compare_counts_sessions_and_not_draws_towards_a_finding() {
    let draws = |sessions: usize| -> Vec<Unit> {
        (0..240)
            .map(|at| {
                let drawn = at % 2 == 0;
                let session = format!("s{}", at % sessions);
                unit(&session, 0.5, drawn, Some(drawn == (at % 10 < 8)))
            })
            .collect()
    };
    assert_eq!(compare(&draws(20)).finding, Finding::TooFewSessions);
    let many = compare(&draws(240));
    assert_eq!(many.finding, Finding::MoreWhenSent);
    assert!(many.low.is_some_and(|low| low > 0.0));
}
