use super::*;

fn weight(judged: i64, applicable: i64, (told, used): (i64, i64)) -> f64 {
    let record = UseRecord {
        judged,
        applicable,
        told,
        used,
    };
    record.match_weight()
}

#[test]
fn the_rank_moves_with_how_often_a_lesson_applied_and_not_with_use_that_only_shows_one_way() {
    assert!((weight(0, 0, (0, 0)) - 1.0).abs() < 1e-12);
    assert!(weight(8, 7, (0, 0)) > 1.5 && weight(8, 1, (0, 0)) < 0.5);
    assert!((weight(0, 0, (9, 9)) - 1.0).abs() < 1e-12);
    assert!((weight(8, 7, (7, 7)) - weight(8, 7, (0, 0))).abs() < 1e-12);
}

#[test]
fn a_lesson_that_sessions_ignored_sinks_the_more_often_they_did() {
    let ignored = |times: i64| weight(20, 20, (20, 20 - times));
    assert!(ignored(0) > 1.9);
    assert!(ignored(20) < 0.1);
    let falling = [0, 1, 5, 12, 20].map(ignored);
    assert!(falling.windows(2).all(|two| two[1] < two[0]), "{falling:?}");
    assert!(
        weight(0, 0, (4, 0)) < 0.2,
        "also where applying cannot be shown"
    );
}

#[test]
fn inputs_written_as_flat_numbers_read_back_the_same() {
    let seen = SelectionInputs {
        prompt_match: Some(0.0),
        recent_match: None,
        situation: Some(-0.2),
        names_match: 0.5,
        words_match: 0.25,
        kind: LessonKind::Warning,
        situational: true,
        program: true,
        chars: 412,
        record: UseRecord {
            judged: 9,
            applicable: 7,
            told: 7,
            used: 3,
        },
    };
    assert_eq!(SelectionInputs::from_flat(&seen.flat()), Some(seen));
    let all_numbers = seen
        .flat()
        .as_object()
        .is_some_and(|flat| flat.values().all(serde_json::Value::is_number));
    assert!(all_numbers);
    assert_eq!(SelectionInputs::from_flat(&serde_json::json!({})), None);
}
