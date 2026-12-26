use super::{Compared, DrawnRow, comparisons, counted};

fn row(session: usize, drawn: bool) -> DrawnRow {
    DrawnRow {
        stage: "model".to_owned(),
        program: Some(false),
        session: format!("session:{session}"),
        chance: 0.05,
        drawn,
        orders: Some(true),
        bans: Some(false),
        names_moment: Some(false),
        did: Some(drawn),
        did_before: Some(false),
        told: Some(false),
        delivered: Some(drawn),
        reached_otherwise: Some(false),
        ..DrawnRow::default()
    }
}

fn find<'a>(all: &'a [Compared], scope: &str, measure: &str) -> Option<&'a Compared> {
    all.iter()
        .find(|one| one.scope == scope && one.measure == measure)
}

#[test]
fn comparisons_keep_a_failed_delivery_in_the_group_it_was_drawn_for() {
    let mut failed = row(1, true);
    failed.delivered = Some(false);
    failed.did = Some(false);
    let rows = [failed, row(2, true), row(3, false), row(4, false)];
    let all = comparisons(&rows);
    let did = find(&all, "all", "did_it").map(|one| one.comparison.sent);
    assert_eq!(did.map(|sent| (sent.assigned, sent.yes)), Some((2, 1)));
    let reached = find(&all, "all", "reached_the_session").map(|one| one.comparison.sent.rate);
    assert_eq!(reached, Some(Some(0.5)));
}

#[test]
fn comparisons_of_a_measure_take_only_lessons_that_can_show_it() {
    let mut ban = row(1, true);
    (ban.orders, ban.bans) = (Some(false), Some(true));
    (ban.did, ban.broke) = (None, Some(true));
    let all = comparisons(&[ban, row(2, false)]);
    let counted = |measure: &str| {
        find(&all, "all", measure).map(|one| {
            (
                one.comparison.sent.assigned,
                one.comparison.kept_back.assigned,
            )
        })
    };
    assert_eq!(counted("broke_it"), Some((1, 0)));
    assert_eq!(counted("did_it"), Some((0, 1)));
    assert_eq!(counted("came_up"), None);
}

#[test]
fn comparisons_count_a_lost_outcome_as_lost_and_not_as_a_no() {
    let mut lost = row(1, false);
    lost.censored = Some("no_capture".to_owned());
    (lost.did, lost.delivered) = (None, None);
    let all = comparisons(&[lost, row(2, false), row(3, true)]);
    let kept = find(&all, "all", "did_it").map(|one| one.comparison.kept_back);
    assert_eq!(kept.map(|arm| (arm.assigned, arm.measured)), Some((2, 1)));
}

#[test]
fn comparisons_are_given_for_each_stage_and_asker() {
    let mut other = row(2, false);
    (other.stage, other.program) = ("learned".to_owned(), Some(true));
    let all = comparisons(&[row(1, true), other]);
    for scope in [
        "all",
        "drawn by model",
        "drawn by learned",
        "asked by a person",
        "asked by a program",
    ] {
        assert!(find(&all, scope, "did_it").is_some(), "{scope}");
    }
}

#[test]
fn a_draw_after_a_tool_step_is_in_no_number_of_the_prompts() {
    let after_a_step = |session, drawn| DrawnRow {
        stage: "step".to_owned(),
        ..row(session, drawn)
    };
    let mut lost = after_a_step(5, false);
    (lost.did, lost.censored) = (None, Some("no_request".to_owned()));
    let rows = [
        row(1, true),
        row(2, false),
        after_a_step(3, true),
        after_a_step(4, false),
        lost,
    ];
    let all = comparisons(&rows);
    let assigned = |scope: &str| {
        find(&all, scope, "did_it").map(|one| {
            let of = &one.comparison;
            (of.sent.assigned, of.kept_back.assigned)
        })
    };
    assert_eq!(assigned("all"), Some((1, 1)));
    assert_eq!(assigned("asked by a person"), Some((1, 1)));
    assert_eq!(assigned("after a tool step"), Some((1, 2)));
    assert_eq!(
        assigned("after a tool step, asked by a person"),
        Some((1, 2))
    );
    assert_eq!(assigned("drawn by step"), None);
    let (prompts, steps) = (counted(&rows, false), counted(&rows, true));
    assert_eq!((prompts.draws, steps.draws), (2, 3));
    assert!(prompts.without_an_outcome.is_empty());
    assert_eq!(steps.without_an_outcome.get("no_request"), Some(&1));
}
