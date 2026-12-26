use super::*;

fn machine(name: &str, in_time: i64) -> MachineTimes {
    MachineTimes {
        machine: name.to_owned(),
        prompts: 140,
        tried: 100,
        cost_p95_us: Some(200),
        newest: 100,
        sessions: 40,
        in_time,
        late: 100 - in_time,
        told_p95_ms: Some(480),
        ..MachineTimes::default()
    }
}

fn waits_for(machines: &[MachineTimes]) -> String {
    match in_time(machines) {
        Verdict::Waits(why) => why,
        other => panic!("it does not wait: {other:?}"),
    }
}

#[test]
fn ninety_five_of_the_newest_hundred_prompts_must_be_in_time_on_each_busy_machine() {
    assert_eq!(in_time(&[machine("a", 95)]), Verdict::Holds);
    assert!(waits_for(&[machine("a", 94)]).contains("a answered 94 of its newest 100"));
    let one_is_slow = waits_for(&[machine("a", 100), machine("b", 60)]);
    assert!(one_is_slow.contains("b answered 60") && !one_is_slow.contains("a answered"));
    let both = waits_for(&[machine("a", 10), machine("b", 60)]);
    assert!(both.contains("a answered 10") && both.contains("b answered 60"));
}

#[test]
fn prompts_that_all_time_out_or_whose_clients_tell_nothing_never_hold() {
    let mut cut_off = machine("a", 0);
    cut_off.cut_off = 100;
    assert!(waits_for(&[cut_off.clone()]).contains("(100 were late, 0 told nothing)"));
    (cut_off.tried, cut_off.cost_p95_us) = (0, None);
    assert!(
        waits_for(&[cut_off]).contains("timed it in"),
        "none got as far as the fit"
    );
    let mut untold = machine("a", 0);
    (untold.late, untold.not_told, untold.told_p95_ms) = (0, 100, None);
    assert!(waits_for(&[untold]).contains("100 told nothing"));
}

#[test]
fn incomplete_timing_waits_and_a_quiet_machine_does_not_hold_the_others_up() {
    assert!(
        waits_for(&[]).contains("no machine"),
        "steps alone give no row"
    );
    let mut few = machine("a", 99);
    few.newest = 99;
    assert!(waits_for(&[few]).contains("99 of 100"));
    let mut without_it = machine("b", 0);
    (without_it.newest, without_it.tried, without_it.cost_p95_us) = (0, 0, None);
    assert!(waits_for(&[machine("a", 99), without_it.clone()]).contains("b timed it in 0"));
    without_it.prompts = 19;
    assert_eq!(
        in_time(&[machine("a", 99), without_it.clone()]),
        Verdict::Holds
    );
    assert!(waits_for(&[without_it]).contains("no machine"));
    let mut one_session = machine("a", 100);
    one_session.sessions = 29;
    assert!(waits_for(&[one_session]).contains("29 of 30 sessions"));
}

#[test]
fn a_slow_path_waits_for_a_real_improvement_and_no_projection_stands_in_for_it() {
    let mut slow = machine("a", 40);
    (
        slow.projected_no_question,
        slow.projected_no_question_when_late,
    ) = (100, 60);
    assert!(waits_for(&[slow.clone()]).contains("a answered 40"));
    assert_eq!(
        too_slow(&[slow.clone()]),
        None,
        "the path is slow, not the fit"
    );
    (slow.in_time, slow.late) = (96, 4);
    assert_eq!(in_time(&[slow]), Verdict::Holds);
}

#[test]
fn a_fit_that_itself_takes_too_much_of_a_prompt_fails() {
    let mut slow = machine("b", 100);
    slow.cost_p95_us = Some(5_001);
    let failed = in_time(&[machine("a", 100), slow.clone()]);
    assert!(matches!(failed, Verdict::Fails(why) if why.contains("5001 microseconds")));
    slow.tried = 19;
    assert_eq!(too_slow(&[slow.clone()]), None, "too few to judge");
    (slow.tried, slow.cost_p95_us) = (100, Some(5_000));
    assert_eq!(in_time(&[slow]), Verdict::Holds);
}
