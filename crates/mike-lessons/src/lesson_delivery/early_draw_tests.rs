use super::*;
use crate::lesson_cache::scores::chosen_choice;
use crate::lesson_cache::situation::Placed;
use crate::lesson_cache::{LessonRoute, SelectionCall, SelectionEstimate, SelectionInputs};

const SHARES: DrawShares = DrawShares {
    held_from_a_person: 0.05,
    held_from_a_program: 0.05,
    below_the_match: 0.005,
};

fn lesson(id: i64, situational: bool) -> InjectableLesson {
    InjectableLesson {
        id,
        kind: "convention".to_owned(),
        text: format!("lesson {id}"),
        topic: None,
        agent_id: None,
        revision: 3,
        route: LessonRoute::Injection,
        source_session: None,
        audience: None,
        situational,
    }
}

fn left<'a>(
    lesson: &'a InjectableLesson,
    left_at: LeftAt,
    applicable: Option<f64>,
) -> Considered<'a> {
    Considered {
        left_at,
        placed: Placed {
            lesson,
            relevance: 0.1,
            choice: Choice {
                inputs: Some(SelectionInputs::default()),
                selection: applicable.map(|applicable| SelectionEstimate {
                    useful: Some(0.01),
                    applicable,
                    call: SelectionCall::Hold,
                    fit: 1,
                }),
                ..Choice::TEXT
            },
        },
    }
}

fn enrolled(left_at: LeftAt, lessons: i64) -> (usize, usize) {
    let (mut drawn, mut kept_back) = (0, 0);
    for id in 0..lessons {
        let lesson = lesson(id, false);
        for one in enrol(("early-draw", 5), SHARES, &[left(&lesson, left_at, None)]) {
            if one.draw.drawn {
                drawn += 1;
            } else {
                kept_back += 1;
            }
        }
    }
    (drawn, kept_back)
}

#[test]
fn every_lesson_the_fit_holds_is_in_one_of_the_two_groups_and_one_in_twenty_goes_out() {
    let (drawn, kept_back) = enrolled(LeftAt::Unlikely, 10_000);
    assert_eq!(drawn + kept_back, 10_000);
    assert!((400..600).contains(&drawn), "{drawn}");
}

#[test]
fn below_the_match_as_many_are_kept_back_for_comparison_as_go_out() {
    let (drawn, kept_back) = enrolled(LeftAt::BelowFloor, 40_000);
    assert!((150..250).contains(&drawn), "{drawn}");
    assert!((150..250).contains(&kept_back), "{kept_back}");
}

#[test]
fn a_lesson_that_goes_out_is_remembered_with_its_draw() {
    let lessons: Vec<_> = (0..400).map(|id| lesson(id, false)).collect();
    let session = "early-draw-remembered";
    for lesson in &lessons {
        let draws = enrol(
            (session, 5),
            SHARES,
            &[left(lesson, LeftAt::Unlikely, None)],
        );
        let drawn = draws.iter().any(|one| one.draw.drawn);
        let remembered = chosen_choice(session, lesson.id).and_then(|choice| choice.draw);
        assert_eq!(remembered.is_some(), drawn);
        assert!(remembered.is_none_or(|draw| (draw.chance - 0.05).abs() < 1e-12));
    }
}

#[test]
fn chosen_lessons_a_full_prompt_and_unmet_situations_are_never_drawn() {
    let always = DrawShares {
        held_from_a_person: 1.0,
        held_from_a_program: 1.0,
        below_the_match: 1.0,
    };
    let (plain, tied) = (lesson(1, false), lesson(2, true));
    let ids = |room, considered: &[Considered<'_>]| -> Vec<i64> {
        enrol(("early-draw-never", room), always, considered)
            .iter()
            .map(|one| one.lesson.id)
            .collect()
    };
    assert!(ids(5, &[left(&plain, LeftAt::Chosen, None)]).is_empty());
    assert!(ids(5, &[left(&plain, LeftAt::OverBudget, None)]).is_empty());
    assert!(ids(0, &[left(&plain, LeftAt::Unlikely, None)]).is_empty());
    assert!(ids(5, &[left(&tied, LeftAt::Unlikely, Some(0.2))]).is_empty());
    assert_eq!(ids(5, &[left(&tied, LeftAt::Unlikely, Some(0.7))]), [2]);
    assert!(ids(5, &[left(&tied, LeftAt::BelowFloor, None)]).is_empty());
}

#[test]
fn a_share_of_nothing_enrols_nobody() {
    let lesson = lesson(1, false);
    for left_at in [LeftAt::Unlikely, LeftAt::BelowFloor, LeftAt::SituationHeld] {
        let none = enrol(
            ("early-draw-off", 5),
            DrawShares::default(),
            &[left(&lesson, left_at, None)],
        );
        assert!(none.is_empty());
    }
}
