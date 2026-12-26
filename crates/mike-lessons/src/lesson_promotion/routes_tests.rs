use super::super::test_support::lesson;
use super::*;

fn memory(id: i64) -> LessonRow {
    LessonRow {
        placement: Some("memory".to_owned()),
        ..lesson(id, None)
    }
}

fn route_of(decisions: &[RouteDecision], id: i64) -> Option<LessonRoute> {
    decisions
        .iter()
        .find(|decision| decision.lesson_id == id)
        .map(|decision| decision.route)
}

#[test]
fn a_lesson_a_hand_written_file_already_says_is_covered_and_names_the_file() {
    let lessons = vec![memory(1), memory(2)];
    let covered = BTreeMap::from([(1, "CLAUDE.md".to_owned())]);
    let decisions = decide_routes(&lessons, &covered);
    assert_eq!(route_of(&decisions, 1), Some(LessonRoute::Covered));
    assert_eq!(decisions[0].covered_by.as_deref(), Some("CLAUDE.md"));
    assert_eq!(route_of(&decisions, 2), Some(LessonRoute::Standing));
    assert!(decisions[1].covered_by.is_none());
}

#[test]
fn standing_lessons_are_the_memory_placed_long_term_or_operator_ones() {
    let mut long_term_agent_less = memory(1);
    long_term_agent_less.source = "judge".to_owned();
    let mut raw_judge = memory(2);
    raw_judge.source = "judge".to_owned();
    raw_judge.stage = "raw".to_owned();
    let mut raw_operator = memory(3);
    raw_operator.stage = "raw".to_owned();
    let unplaced = LessonRow {
        placement: None,
        ..lesson(4, None)
    };
    let decisions = decide_routes(
        &[long_term_agent_less, raw_judge, raw_operator, unplaced],
        &BTreeMap::new(),
    );
    assert_eq!(route_of(&decisions, 1), Some(LessonRoute::Standing));
    assert_eq!(route_of(&decisions, 2), Some(LessonRoute::Injection));
    assert_eq!(route_of(&decisions, 3), Some(LessonRoute::Standing));
    assert_eq!(route_of(&decisions, 4), Some(LessonRoute::Standing));
}

#[test]
fn a_lesson_a_session_saved_does_not_stand_as_the_operators_before_it_is_long_term() {
    let raw = |id| LessonRow {
        stage: "raw".to_owned(),
        ..memory(id)
    };
    let generated = std::collections::BTreeSet::from([1, 3]);
    let rows: Vec<LessonRow> = [raw(1), raw(2), memory(3)]
        .into_iter()
        .map(|row| row.attributed(&generated))
        .collect();
    let sources: Vec<&str> = rows.iter().map(|row| row.source.as_str()).collect();
    assert_eq!(sources, ["session", "operator", "session"]);
    let decisions = decide_routes(&rows, &BTreeMap::new());
    assert_eq!(route_of(&decisions, 1), Some(LessonRoute::Injection));
    assert_eq!(route_of(&decisions, 2), Some(LessonRoute::Standing));
    assert_eq!(route_of(&decisions, 3), Some(LessonRoute::Standing));
}

#[test]
fn a_worked_example_never_stands_however_long_it_is_kept() {
    let by_topic = LessonRow {
        topic: Some("technique:check-the-receiver".to_owned()),
        ..memory(1)
    };
    let by_source = LessonRow {
        source: "worked_example".to_owned(),
        ..memory(2)
    };
    let decisions = decide_routes(&[by_topic, by_source], &BTreeMap::new());
    assert!(decisions.iter().all(|d| d.route == LessonRoute::Injection));
}

#[test]
fn lessons_that_feed_skills_or_belong_to_an_agent_or_a_shared_workflow_stay_injected() {
    let skill = LessonRow {
        placement: Some("skill".to_owned()),
        ..lesson(1, None)
    };
    let unplaced_with_topic = LessonRow {
        placement: None,
        ..lesson(2, Some("deploy"))
    };
    let agent = LessonRow {
        agent_id: Some(7),
        ..memory(3)
    };
    let shared = LessonRow {
        topic: Some("shared:release".to_owned()),
        ..memory(4)
    };
    let verifier = LessonRow {
        topic: Some("verifier:met".to_owned()),
        ..memory(5)
    };
    let rule = LessonRow {
        placement: Some("rule".to_owned()),
        ..lesson(6, None)
    };
    let decisions = decide_routes(
        &[skill, unplaced_with_topic, agent, shared, verifier, rule],
        &BTreeMap::new(),
    );
    assert!(decisions.iter().all(|d| d.route == LessonRoute::Injection));
}

#[test]
fn at_most_sixty_lessons_stand_and_the_newest_win() {
    let lessons: Vec<LessonRow> = (1..=70).map(memory).collect();
    let decisions = decide_routes(&lessons, &BTreeMap::new());
    let standing: Vec<i64> = decisions
        .iter()
        .filter(|d| d.route == LessonRoute::Standing)
        .map(|d| d.lesson_id)
        .collect();
    assert_eq!(standing.len(), STANDING_CAP);
    assert_eq!(standing.first(), Some(&11));
    assert_eq!(standing.last(), Some(&70));
    assert_eq!(route_of(&decisions, 10), Some(LessonRoute::Injection));
}

#[test]
fn a_covered_lesson_does_not_take_a_standing_place() {
    let lessons: Vec<LessonRow> = (1..=61).map(memory).collect();
    let covered = BTreeMap::from([(61, "AGENTS.md".to_owned())]);
    let decisions = decide_routes(&lessons, &covered);
    assert_eq!(route_of(&decisions, 61), Some(LessonRoute::Covered));
    assert_eq!(route_of(&decisions, 1), Some(LessonRoute::Standing));
}

#[test]
fn the_decision_carries_the_lesson_revision_and_project() {
    let mut row = memory(5);
    row.revision = 4;
    row.project_id = 9;
    let decisions = decide_routes(&[row], &BTreeMap::new());
    assert_eq!((decisions[0].revision, decisions[0].project_id), (4, 9));
}

#[test]
fn standing_rows_come_newest_first() {
    let lessons = vec![memory(1), memory(2), memory(3)];
    let decisions = decide_routes(&lessons, &BTreeMap::from([(2, "CLAUDE.md".to_owned())]));
    let rows = standing_rows(&lessons, &decisions);
    assert_eq!(
        rows.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![3, 1]
    );
}

#[test]
fn routes_operator_audience_lesson_goes_by_injection_and_any_or_undecided_stays_standing() {
    let for_operator = LessonRow {
        audience: Some("operator".to_owned()),
        ..memory(1)
    };
    let for_any = LessonRow {
        audience: Some("any".to_owned()),
        ..memory(2)
    };
    let undecided = memory(3);
    let decisions = decide_routes(&[for_operator, for_any, undecided], &BTreeMap::new());
    assert_eq!(route_of(&decisions, 1), Some(LessonRoute::Injection));
    assert_eq!(route_of(&decisions, 2), Some(LessonRoute::Standing));
    assert_eq!(route_of(&decisions, 3), Some(LessonRoute::Standing));
}

#[test]
fn routes_stage_role_lesson_never_enters_the_standing_set() {
    let for_a_stage = LessonRow {
        audience: Some("stage_role".to_owned()),
        ..memory(1)
    };
    let decisions = decide_routes(&[for_a_stage], &BTreeMap::new());
    assert_eq!(route_of(&decisions, 1), Some(LessonRoute::Injection));
}

#[test]
fn routes_without_a_place_for_the_standing_file_go_by_injection() {
    let lessons = vec![memory(1), memory(2)];
    let mut decisions = decide_routes(&lessons, &BTreeMap::from([(2, "CLAUDE.md".to_owned())]));
    assert_eq!(route_of(&decisions, 1), Some(LessonRoute::Standing));
    deliver_by_injection(&mut decisions);
    assert_eq!(route_of(&decisions, 1), Some(LessonRoute::Injection));
    assert_eq!(route_of(&decisions, 2), Some(LessonRoute::Covered));
    assert!(standing_rows(&lessons, &decisions).is_empty());
}
