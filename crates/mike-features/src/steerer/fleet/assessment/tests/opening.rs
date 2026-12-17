use super::super::fold::{Opening, Shown, Writing};
use super::super::{Because, SETTLED_AT};
use super::*;
use crate::steerer::verdict::{ChecklistItem, Need, SteererVerdict};

const V4: &str = "v4";

fn two_goals() -> Vec<Criterion> {
    vec![goal("The panel is reachable."), goal("The tests pass.")]
}

#[test]
fn a_done_goal_settles_and_a_missing_one_is_asked_again_with_the_earlier_answer() {
    let mut a = Assessment::default();
    let criteria = two_goals();
    a.visit(
        &criteria,
        &opening(1, V4),
        &[(Status::Done, SETTLED_AT), (Status::Missing, 0.95)],
    );
    a.open(&criteria, &opening(2, V4));
    let asked = a.to_ask(&criteria);
    assert_eq!(texts(&asked), ["The tests pass."]);
    let so_far = asked[0].so_far.as_ref();
    assert_eq!(so_far.and_then(|s| s.status), Some(Status::Missing));
    assert_eq!(so_far.and_then(|s| s.turn_id), Some(1));
    assert_eq!(so_far.and_then(|s| s.opened_again), None);
}

#[test]
fn only_a_confident_done_settles() {
    for (status, probability) in [
        (Status::Done, SETTLED_AT - 0.01),
        (Status::Missing, 1.0),
        (Status::OpenStated, 1.0),
    ] {
        let mut a = Assessment::default();
        a.visit(
            &[goal("It ships.")],
            &opening(1, V4),
            &[(status, probability)],
        );
        assert!(!a.items[0].settled, "{status:?} {probability}");
    }
}

#[test]
fn rules_and_criteria_for_every_turn_never_settle() {
    let mut a = Assessment::default();
    let criteria = [
        goal("Never touch omit."),
        goal("Every message gets an answer."),
        goal("Always name the file."),
        goal("Each commit has a test."),
    ];
    a.visit(
        &criteria,
        &opening(1, V4),
        &[
            (Status::NotShownBroken, 1.0),
            (Status::Done, 1.0),
            (Status::Done, 1.0),
            (Status::Done, 1.0),
        ],
    );
    assert!(a.items.iter().all(|item| !item.settled));
}

#[test]
fn a_correction_opens_settled_items_once_and_records_why() {
    let mut a = Assessment::default();
    let criteria = [goal("It ships.")];
    a.visit(&criteria, &opening(1, V4), &[(Status::Done, 0.9)]);
    let corrected = |input| Opening {
        corrected_by: Some(7),
        newest_ask: Some(8),
        ..opening(input, V4)
    };
    let asked = a.visit(&criteria, &corrected(2), &[(Status::Done, 0.9)]);
    let reason = asked[0].so_far.as_ref().and_then(|s| s.opened_again);
    assert_eq!(reason, Some("operator_correction"));
    let recorded = a.items[0].opened_again;
    assert_eq!(
        recorded.map(|o| o.because),
        Some(Because::OperatorCorrection)
    );
    a.open(&criteria, &corrected(3));
    assert!(a.to_ask(&criteria).is_empty());
    assert_eq!(a.items[0].opened_again, None);
}

#[test]
fn new_rules_open_settled_items_and_a_new_text_is_a_new_criterion() {
    let mut a = Assessment::default();
    let criteria = [goal("It ships.")];
    a.visit(&criteria, &opening(1, V4), &[(Status::Done, 0.9)]);
    a.open(&criteria, &opening(2, "v5"));
    assert_eq!(
        a.items[0].opened_again.map(|o| o.because),
        Some(Because::Rubric)
    );
    let mut b = Assessment::default();
    b.visit(&criteria, &opening(1, V4), &[(Status::Done, 0.9)]);
    let changed = [goal("It ships on Friday.")];
    b.open(&changed, &opening(2, V4));
    let asked = b.to_ask(&changed);
    assert_eq!(texts(&asked), ["It ships on Friday."]);
    assert_eq!(asked[0].so_far, None);
}

#[test]
fn criteria_are_matched_by_text_and_words_wherever_they_stand() {
    let mut a = Assessment::default();
    let criteria = two_goals();
    a.visit(
        &criteria,
        &opening(1, V4),
        &[(Status::Done, 0.9), (Status::Missing, 0.9)],
    );
    let moved = [criteria[1].clone(), goal("New."), criteria[0].clone()];
    a.open(&moved, &opening(2, V4));
    assert_eq!(texts(&a.to_ask(&moved)), ["The tests pass.", "New."]);

    let long = |middle: &str| format!("{}{middle}{}", "a".repeat(300), "z".repeat(300));
    let alike = [goal(&long("1")), goal(&long("2"))];
    let mut b = Assessment::default();
    b.visit(
        &alike,
        &opening(1, V4),
        &[(Status::Done, 0.9), (Status::Missing, 0.9)],
    );
    assert_eq!(b.items[0].text, b.items[1].text);
    b.open(&alike, &opening(2, V4));
    assert_eq!(b.to_ask(&alike), {
        let mut asked = vec![alike[1].clone()];
        asked[0].so_far = b.to_ask(&alike)[0].so_far.clone();
        asked
    });
}

#[test]
fn a_settled_item_stays_in_the_checklist_of_the_verdict() {
    let mut a = Assessment::default();
    let criteria = two_goals();
    a.visit(
        &criteria,
        &opening(1, V4),
        &[(Status::Done, 0.9), (Status::Missing, 0.9)],
    );
    a.visit(&criteria, &opening(2, V4), &[(Status::Missing, 0.8)]);
    let whole = a.checklist(&criteria, 0.9);
    assert_eq!(whole.items.len(), 2);
    assert!(whole.fires());
    assert_eq!(whole.flagged().len(), 1);
}

#[test]
fn only_done_and_broken_count_in_an_earlier_part_and_a_break_stays_for_its_input() {
    let criteria = [goal("It ships."), goal("Never touch omit.")];
    let mut a = Assessment::default();
    a.open(&criteria, &opening(5, V4));
    let asked = a.to_ask(&criteria);
    let part = [(Status::Missing, 0.9), (Status::Broken, 0.8)];
    a.reply(&asked, &part, &seen(5, true));
    assert_eq!(a.items[0].status, None);
    a.version = 1;
    a.open(&criteria, &opening(5, V4));
    let asked = a.to_ask(&criteria);
    let last = [(Status::Done, 0.9), (Status::NotShownBroken, 0.9)];
    a.reply(&asked, &last, &seen(5, false));
    assert!(a.checklist(&criteria, 0.0).fires());
    a.version = 2;
    let next = a.visit(&criteria, &opening(6, V4), &[(Status::NotShownBroken, 0.9)]);
    assert_eq!(texts(&next), ["Never touch omit."]);
    assert!(!a.checklist(&criteria, 0.9).fires());
}

fn line(criterion: &str, status: &str, evidence: &str) -> ChecklistItem {
    ChecklistItem {
        criterion: criterion.to_owned(),
        status: status.to_owned(),
        evidence: evidence.to_owned(),
    }
}

fn written(lines: Vec<ChecklistItem>) -> SteererVerdict {
    SteererVerdict {
        fires: false,
        confidence: 0.5,
        reason: String::new(),
        nudge: String::new(),
        need: Need::Low,
        checklist: lines,
    }
}

fn shown() -> Shown {
    Shown {
        requests: ["41".to_owned()].into(),
        tools: ["toolu_a".to_owned()].into(),
    }
}

#[test]
fn a_written_done_settles_only_with_a_citation_that_was_shown() {
    let shown = shown();
    let writing = Writing {
        shown: &shown,
        may_add: true,
        keep_text: true,
    };
    let mut a = Assessment::default();
    a.open(&[], &opening(1, V4));
    let lines = vec![
        line("One", "done", "req 41"),
        line("Two", "done", "tool toolu_a"),
        line("Three", "done", "req 99"),
        line("Four", "not_done", "req 41"),
        line("Five", "done", "41 files"),
    ];
    a.write(&written(lines), &seen(1, false), &writing);
    let settled: Vec<bool> = a.items.iter().map(|i| i.settled).collect();
    assert_eq!(settled, [true, true, false, false, false]);

    a.version = 1;
    a.open(&[], &opening(2, V4));
    let again = vec![
        line("1. one.", "not_done", "req 41"),
        line("Four", "done", "req 41"),
    ];
    a.write(&written(again), &seen(2, false), &writing);
    assert_eq!(a.items.len(), 5);
    assert!(a.items[0].settled && a.items[3].settled);
}

#[test]
fn a_sixteenth_open_item_is_counted_and_not_added() {
    let shown = shown();
    let writing = Writing {
        shown: &shown,
        may_add: true,
        keep_text: true,
    };
    let mut a = Assessment::default();
    let open = |n: usize| line(&format!("Goal {n}"), "not_done", "req 41");
    a.write(
        &written((0..16).map(open).collect()),
        &seen(1, false),
        &writing,
    );
    assert_eq!((a.items.len(), a.not_added), (15, 1));
    a.items[3].settled = true;
    a.write(&written(vec![open(20)]), &seen(2, false), &writing);
    assert_eq!((a.items.len(), a.not_added), (15, 1));
    assert!(!a.items.iter().any(|i| i.text == "Goal 3"));
}

#[test]
fn with_retention_off_no_written_text_is_saved() {
    let shown = shown();
    let writing = Writing {
        shown: &shown,
        may_add: true,
        keep_text: false,
    };
    let mut a = Assessment::default();
    a.write(
        &written(vec![line("A private ask", "done", "req 41")]),
        &seen(1, false),
        &writing,
    );
    let body = a.to_save("m", Vec::new()).body.to_string();
    assert!(!body.contains("private"), "{body}");
    assert_eq!(a.items[0].status, Some(Status::Done));
    assert!(!a.shows_items());
}

#[test]
fn a_rule_is_judged_on_new_evidence_and_needs_a_sure_answer_in_an_earlier_part() {
    let criteria = [goal("Never touch omit.")];
    let mut a = Assessment::default();
    a.visit(&criteria, &opening(1, V4), &[(Status::Broken, 0.9)]);
    a.open(&criteria, &opening(2, V4));
    let asked = a.to_ask(&criteria);
    assert_eq!(asked[0].so_far, None);
    a.reply(&asked, &[(Status::Broken, 0.79)], &seen(2, true));
    a.reply(&asked, &[(Status::NotShownBroken, 0.9)], &seen(2, false));
    assert!(!a.checklist(&criteria, 0.9).fires());
}
