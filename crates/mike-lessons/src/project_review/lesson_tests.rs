use super::*;
use crate::project_review::decide::entry;
use crate::project_review::test_support::{dispute, generated, verdict};

type Change = fn(&mut Lesson);

fn unfit(judged: i64) -> Lesson {
    generated(1, Counts::from([judged, 0, 0, 0, judged]))
}

fn well_used_and_disputed() -> Lesson {
    let mut lesson = generated(1, Counts::from([40, 38, 1, 2, 0]));
    lesson.disputed = 1;
    lesson
}

const PROTECTED: [Change; 4] = [
    |l| l.own = false,
    |l| l.active = false,
    |l| l.author = Author::Person,
    |l| l.author = Author::NotRecorded,
];

#[test]
fn a_kept_lesson_opens_again_when_something_new_is_known() {
    let quiet = verdict(1, 1, "ignored");
    let decided = |judged, decision, then: i64| Lesson {
        last: Some(entry(&unfit(then), decision, &[])),
        ..unfit(judged)
    };
    let kept = |judged, then| decided(judged, Decision::Keep, then);
    assert!(kept(11, 6).settled(&[&quiet]));
    assert!(!kept(12, 6).settled(&[&quiet]), "twice as many sessions");
    assert!(
        !kept(5, 6).settled(&[&quiet]),
        "it was kept on verdicts that no longer count"
    );
    assert!(!kept(7, 6).settled(&[&dispute(2, 1)]));
    assert!(!kept(7, 6).settled(&[&verdict(2, 1, "corrected_anyway")]));
    let mut edited = kept(7, 6);
    edited.revision = 2;
    assert!(!edited.settled(&[&quiet]));
    assert!(!decided(7, Decision::Watch, 6).settled(&[&quiet]));
    assert!(!unfit(7).settled(&[&quiet]));
    let mut retired = unfit(7);
    retired.active = false;
    assert!(retired.settled(&[&quiet]));
}

#[test]
fn a_correction_of_another_text_does_not_open_a_kept_lesson() {
    let kept = Lesson {
        last: Some(entry(&unfit(6), Decision::Keep, &[])),
        ..unfit(7)
    };
    let mut on_another_text = dispute(2, 1);
    on_another_text.of_current_text = false;
    assert!(kept.settled(&[&on_another_text]));
}

#[test]
fn a_rewording_needs_ten_sessions_and_at_most_a_tenth_used() {
    let mut weak = unfit(10);
    weak.counts.used = 1;
    assert_eq!(weak.may_be_reworded(), Ok(()));
    weak.counts.used = 2;
    assert!(weak.may_be_reworded().is_err());
    assert!(unfit(9).may_be_reworded().is_err());
    let others: [Change; 3] = [
        |l| l.rewordings = 2,
        |l| l.in_rules_file = true,
        |l| l.worked_example = true,
    ];
    for change in PROTECTED.into_iter().chain(others) {
        let mut other = unfit(30);
        change(&mut other);
        assert!(other.may_be_reworded().is_err());
    }
}

#[test]
fn rules_file_lesson_may_leave_the_file_after_any_number_of_rewordings() {
    let mut weak = unfit(10);
    assert!(
        weak.may_leave_rules_file().is_err(),
        "it is not in the file"
    );
    weak.in_rules_file = true;
    weak.rewordings = 5;
    assert_eq!(weak.may_leave_rules_file(), Ok(()));
    weak.author = Author::Person;
    assert!(weak.may_leave_rules_file().is_err());
}

#[test]
fn many_uses_do_not_protect_a_disputed_lesson_and_misfits_alone_do_not_dispute_it() {
    assert_eq!(well_used_and_disputed().may_be_withdrawn(), Ok(()));
    assert_eq!(well_used_and_disputed().may_be_reworded(), Ok(()));
    let mut said_again = unfit(30);
    said_again.counts.corrected = 30;
    for undisputed in [unfit(30), said_again] {
        assert!(undisputed.may_be_withdrawn().is_err());
    }
}

#[test]
fn a_disputed_lesson_of_a_person_or_of_nobody_known_is_not_withdrawn() {
    for change in PROTECTED {
        let mut other = well_used_and_disputed();
        change(&mut other);
        assert!(other.may_be_withdrawn().is_err());
        assert!(!other.allowed().contains("may be withdrawn"));
        assert!(
            other
                .may_be_withdrawn_with(&well_used_and_disputed())
                .is_err()
        );
    }
}

#[test]
fn an_author_that_is_not_known_by_name_counts_as_not_recorded() {
    assert_eq!(Author::from_code("generated"), Author::Generated);
    assert_eq!(Author::from_code("person"), Author::Person);
    for other in ["not_recorded", "", "someone"] {
        assert_eq!(Author::from_code(other), Author::NotRecorded);
    }
}
