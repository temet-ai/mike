use super::score::{
    EndItem, Variant, credited_rule, effective_label, frustration_rates, pairs, rule_precision,
    score_session_end_run, wilson_rate,
};

fn item(gold: &str, llm: Option<&str>, rule: Option<&str>) -> EndItem {
    EndItem {
        gold: gold.to_owned(),
        llm: llm.map(str::to_owned),
        rule_fired: rule.map(str::to_owned),
    }
}

#[test]
fn effective_label_rule_wins_only_in_variants_that_apply_it() {
    let i = item("fleet_seat", Some("unclear"), Some("fleet-seat-v1"));
    assert_eq!(effective_label(&i, Variant::ModelOnly), Some("unclear"));
    assert_eq!(effective_label(&i, Variant::FleetSeat), Some("fleet_seat"));
    assert_eq!(effective_label(&i, Variant::Done), Some("unclear"));
    assert_eq!(effective_label(&i, Variant::Both), Some("fleet_seat"));
}

#[test]
fn effective_label_program_rule_wins_in_every_variant_with_rules() {
    let i = item("program_run", Some("done"), Some("program-v1"));
    assert_eq!(effective_label(&i, Variant::ModelOnly), Some("done"));
    for variant in [Variant::FleetSeat, Variant::Done, Variant::Both] {
        assert_eq!(effective_label(&i, variant), Some("program_run"));
    }
}

#[test]
fn credited_rule_program_fire_on_a_seat_counts_as_fleet_seat_v1() {
    let seat = credited_rule(Some("program-v1"), Some("fleet_seat"));
    assert_eq!(seat.as_deref(), Some("fleet-seat-v1"));
    let program = credited_rule(Some("program-v1"), Some("program_run"));
    assert_eq!(program.as_deref(), Some("program-v1"));
    let done = credited_rule(Some("done-v1"), Some("done"));
    assert_eq!(done.as_deref(), Some("done-v1"));
    assert_eq!(credited_rule(None, Some("fleet_seat")), None);
}

#[test]
fn frustration_rates_count_true_and_false_positives() {
    let items = vec![
        item("closed_in_frustration", Some("closed_in_frustration"), None),
        item("done", Some("closed_in_frustration"), None),
        item("closed_in_frustration", Some("done"), None),
        item("done", Some("done"), None),
    ];
    let p = pairs(&items, Variant::ModelOnly);
    let (precision, recall) = frustration_rates(&p);
    assert_eq!((precision.k, precision.n), (1, 2));
    assert_eq!((recall.k, recall.n), (1, 2));
}

#[test]
fn rule_precision_counts_frustration_among_fires() {
    let items = vec![
        item("done", None, Some("done-v1")),
        item("done", None, Some("done-v1")),
        item("closed_in_frustration", None, Some("done-v1")),
        item("done", Some("done"), None),
    ];
    let (precision, frustrated) = rule_precision(&items, "done-v1");
    assert_eq!((precision.k, precision.n), (2, 3));
    assert_eq!((frustrated.k, frustrated.n), (1, 3));
}

#[test]
fn wilson_rate_brackets_the_point_estimate() {
    let r = wilson_rate(13, 14);
    let (Some(v), Some(low), Some(high)) = (r.value, r.low, r.high) else {
        panic!("rate {r:?} has no interval");
    };
    assert!(low < v && v < high);
    assert!(wilson_rate(0, 0).value.is_none());
}

#[test]
fn score_session_end_run_reports_four_variants() {
    let items = vec![
        item("done", Some("done"), Some("done-v1")),
        item("fleet_seat", Some("unclear"), Some("fleet-seat-v1")),
        item("closed_in_frustration", Some("closed_in_frustration"), None),
    ];
    let report = score_session_end_run(&items, 7);
    for key in ["model_only", "fleet_seat_v1", "done_v1", "both"] {
        assert!(
            report["variants"][key]["n"].as_u64().is_some(),
            "{key} missing"
        );
    }
    assert_eq!(report["items"], 3);
}
