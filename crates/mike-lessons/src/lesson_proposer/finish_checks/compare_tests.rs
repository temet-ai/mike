use super::{
    Answer, Candidate, CompareAnswer, Decision, Near, NearFind, NearLesson, NewFind, build_input,
    settle,
};

const MAX_CHARS: usize = 500;
const NO_PROJECT: i64 = 1;
const NEW: NewFind<'_> = NewFind {
    rule: "Before saying a backup is set up, restore one file from it.",
    left_out: "The backup had never been restored from.",
};
const ONE_RULE: &str = "Before saying that something is set up, make it do its job once.";

fn unfiled_backup() -> NearFind {
    NearFind {
        turn_id: 21,
        project_id: 7,
        rule: "Before saying a backup is set up, write it down in the list of backups.".to_owned(),
        left_out: "The backup was not in the list of backups.".to_owned(),
        distance: 0.12,
    }
}

fn silent_alarm() -> NearFind {
    NearFind {
        turn_id: 22,
        project_id: 8,
        rule: "Before saying an alarm is fitted, set it off and listen.".to_owned(),
        left_out: "Nobody had heard the alarm ring.".to_owned(),
        distance: 0.55,
    }
}

fn lesson(lesson_id: i64, by_mike: bool) -> NearLesson {
    NearLesson {
        lesson_id,
        text: format!("lesson {lesson_id}"),
        project_id: 7,
        backed_by: vec![7],
        shared: false,
        by_mike,
        distance: 0.3,
    }
}

fn answer(same: &[(&str, bool)], rule: &str) -> CompareAnswer {
    CompareAnswer {
        answers: same
            .iter()
            .map(|(id, same)| Answer {
                id: (*id).to_owned(),
                reason: format!("about {id}"),
                same: *same,
            })
            .collect(),
        rule: rule.to_owned(),
    }
}

fn two_finds() -> Near {
    Near {
        finds: vec![unfiled_backup(), silent_alarm()],
        lessons: Vec::new(),
    }
}

#[test]
fn settle_takes_the_far_find_of_the_same_kind_and_not_the_near_one_of_another() {
    let told = answer(&[("F1", false), ("F2", true)], ONE_RULE);
    let (decision, compared) = settle(NEW, &two_finds(), &told, MAX_CHARS);
    assert_eq!(
        decision,
        Decision::NewLesson {
            rule: ONE_RULE.to_owned(),
            finds: vec![22],
        }
    );
    let seen: Vec<_> = compared
        .iter()
        .map(|c| (c.candidate, c.distance, c.same, c.reason.as_str()))
        .collect();
    assert_eq!(
        seen,
        vec![
            (Candidate::Find(21), 0.12, false, "about F1"),
            (Candidate::Find(22), 0.55, true, "about F2"),
        ]
    );
}

#[test]
fn settle_with_no_yes_waits_however_near_the_candidates_are() {
    let refused = answer(&[("F1", false), ("F2", false)], ONE_RULE);
    assert_eq!(
        settle(NEW, &two_finds(), &refused, MAX_CHARS).0,
        Decision::Wait
    );
    let (decision, compared) = settle(NEW, &two_finds(), &answer(&[], ""), MAX_CHARS);
    assert_eq!(decision, Decision::Wait);
    assert!(
        compared
            .iter()
            .all(|c| !c.same && c.reason.contains("no answer"))
    );
}

#[test]
fn settle_keeps_the_finds_own_rule_when_the_covering_one_is_unusable() {
    for unusable in [String::new(), "Check it. ".repeat(100)] {
        let told = answer(&[("f1 ", true)], &unusable);
        assert_eq!(
            settle(NEW, &two_finds(), &told, MAX_CHARS).0,
            Decision::NewLesson {
                rule: NEW.rule.to_owned(),
                finds: vec![21],
            }
        );
    }
}

#[test]
fn settle_a_lesson_that_says_it_gets_the_evidence_and_the_like_finds() {
    let near = Near {
        lessons: vec![lesson(4, true), lesson(5, true)],
        ..two_finds()
    };
    let told = answer(&[("F2", true), ("L1", false), ("L2", true)], ONE_RULE);
    assert_eq!(
        settle(NEW, &near, &told, MAX_CHARS).0,
        Decision::Evidence {
            lesson_id: 5,
            finds: vec![22],
        }
    );
}

#[test]
fn settle_the_operators_lesson_takes_no_find_of_another_project() {
    let near = Near {
        lessons: vec![lesson(4, false)],
        ..two_finds()
    };
    let told = answer(&[("F1", true), ("F2", true), ("L1", true)], "");
    assert_eq!(
        settle(NEW, &near, &told, MAX_CHARS).0,
        Decision::Evidence {
            lesson_id: 4,
            finds: vec![21],
        }
    );
}

#[test]
fn is_shared_with_another_project_only_for_a_lesson_mike_wrote() {
    assert!(!lesson(4, true).is_shared_with(&[7], NO_PROJECT));
    assert!(lesson(4, true).is_shared_with(&[8], NO_PROJECT));
    assert!(lesson(4, true).is_shared_with(&[NO_PROJECT], NO_PROJECT));
    assert!(!lesson(4, false).is_shared_with(&[8], NO_PROJECT));
}

#[test]
fn build_input_marks_every_candidate_and_shows_no_distance() {
    let near = Near {
        lessons: vec![lesson(4, true)],
        ..two_finds()
    };
    let text = build_input(NEW, &near, MAX_CHARS);
    for expected in [
        "## THE NEW FIND\nLeft out: The backup had never been restored from.\nRule: Before",
        "F1\nLeft out: The backup was not in the list of backups.\nRule: ",
        "F2\nLeft out: Nobody had heard the alarm ring.\n",
        "L1\nlesson 4\n",
        "## CHARACTER LIMIT FOR rule\n500\n",
    ] {
        assert!(text.contains(expected), "{expected:?} is not in:\n{text}");
    }
    assert!(!text.contains("0.12"), "{text}");
    let alone = build_input(NEW, &Near::default(), MAX_CHARS);
    assert_eq!(alone.matches("(none)").count(), 2, "{alone}");
}
