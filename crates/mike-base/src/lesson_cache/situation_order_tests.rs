use super::*;
use crate::lesson_cache::snapshot::LessonRoute;

fn lesson(id: i64) -> InjectableLesson {
    InjectableLesson {
        id,
        kind: "correction".to_owned(),
        text: format!("rule {id}"),
        topic: Some("caching".to_owned()),
        agent_id: None,
        revision: 1,
        route: LessonRoute::Injection,
        source_session: None,
        audience: None,
        situational: false,
    }
}

#[test]
fn a_scored_situation_goes_first_and_an_unmet_one_is_held() {
    let lessons: Vec<InjectableLesson> = (1..=5).map(lesson).collect();
    let calls = [
        SituationCall::Text,
        SituationCall::Hold(-0.4),
        SituationCall::Rank(0.1),
        SituationCall::Rank(0.3),
        SituationCall::Text,
    ];
    let rows = lessons
        .iter()
        .zip(calls)
        .map(|(lesson, call)| Judged {
            placed: Placed {
                lesson,
                relevance: 0.5,
                choice: Choice::TEXT,
            },
            call,
        })
        .collect();
    let found = sorted(rows);
    let ids = |rows: &[Placed<'_>]| -> Vec<i64> { rows.iter().map(|one| one.lesson.id).collect() };
    assert_eq!(ids(&found.likely), [4, 3, 1, 5]);
    assert_eq!(ids(&found.situation_held), [2]);
}
