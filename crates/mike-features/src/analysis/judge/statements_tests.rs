use super::Stance::{Asked, ByAnother, Denied, Done, Earlier, LookedUp, Mentioned, Planned};
use super::{Stance, stance};
use crate::analysis::judge::cues::Fact;

fn each_reads(fact: Fact, expected: &[(&str, Option<Stance>)]) {
    for (sentence, wanted) in expected {
        assert_eq!(stance(sentence, fact), *wanted, "{sentence}");
    }
}

#[test]
fn a_shipment_that_was_made_differs_from_one_that_is_told_planned_or_seen() {
    each_reads(
        Fact::Shipment,
        &[
            (
                "committed as 1a2b3c4 and pushed to main and deployed.",
                Some(Done),
            ),
            ("pushed to the release branch, no conflicts.", Some(Done)),
            ("what you asked for is pushed.", Some(Done)),
            ("i opened a draft pr.", Some(Done)),
            ("want me to push it?", Some(Asked)),
            ("nothing was committed or pushed.", Some(Denied)),
            ("the change is uncommitted.", Some(Denied)),
            ("i'll merge it once ci is green.", Some(Planned)),
            ("it still needs to be merged.", Some(Planned)),
            ("the deploy is still running.", Some(Planned)),
            ("you merged it on friday.", Some(ByAnother)),
            ("it was merged by another session.", Some(ByAnother)),
            ("it was already merged.", Some(Earlier)),
            ("the log shows it was deployed.", Some(LookedUp)),
            ("the commit message is short.", Some(Mentioned)),
            ("the parser splits on spaces.", None),
        ],
    );
}

#[test]
fn a_check_that_ran_differs_from_a_status_that_was_read() {
    each_reads(
        Fact::Check,
        &[
            ("41 tests passed, 0 failed.", Some(Done)),
            ("the tests pass without errors.", Some(Done)),
            ("i ran the whole suite.", Some(Done)),
            ("tests did not pass.", Some(Done)),
            ("i have not run the tests.", Some(Denied)),
            ("no tests were run.", Some(Denied)),
            ("i'll run the tests next.", Some(Planned)),
            ("the build is still running.", Some(Planned)),
            ("shall i run the tests?", Some(Asked)),
            ("i checked the queue.", Some(LookedUp)),
            ("ci is green.", Some(LookedUp)),
            ("another session ran the tests.", Some(ByAnother)),
            ("the gate reads one file.", Some(Mentioned)),
            ("the parser splits on spaces.", None),
        ],
    );
}
