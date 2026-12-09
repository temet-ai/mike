use super::*;

fn lesson_row(k_before: i32, n_before: i32, k_after: i32, n_after: i32) -> LessonActionRow {
    LessonActionRow {
        lesson_id: 1,
        text: "example".to_owned(),
        stage: "daily".to_owned(),
        source: "directive".to_owned(),
        created_at: Utc::now(),
        project_path: Some("proj".to_owned()),
        k_before: Some(k_before),
        n_before: Some(n_before),
        window_start_before: Some(Utc::now()),
        window_end_before: Some(Utc::now()),
        k_after: Some(k_after),
        n_after: Some(n_after),
        window_start_after: Some(Utc::now()),
        window_end_after: Some(Utc::now()),
    }
}

fn guard_row(
    k_holdback: i32,
    n_holdback: i32,
    k_treated: i32,
    n_treated: i32,
) -> GuardQuestionActionRow {
    GuardQuestionActionRow {
        question: "relapse".to_owned(),
        mode: "apply".to_owned(),
        k_holdback: Some(k_holdback),
        n_holdback: Some(n_holdback),
        window_start_holdback: Some(Utc::now()),
        window_end_holdback: Some(Utc::now()),
        k_treated: Some(k_treated),
        n_treated: Some(n_treated),
        window_start_treated: Some(Utc::now()),
        window_end_treated: Some(Utc::now()),
    }
}

#[test]
fn lesson_effect_below_the_read_point_reports_not_enough_data() {
    let row = lesson_row(1, 5, 2, 10);
    match lesson_effect(&row) {
        EffectView::NotEnoughData {
            n_before, n_after, ..
        } => {
            assert_eq!((n_before, n_after), (5, 10));
        }
        other => panic!("expected NotEnoughData below the read point, got {other:?}"),
    }
}

#[test]
fn lesson_effect_at_the_read_point_reports_a_newcombe_interval_with_its_read_point() {
    let row = lesson_row(8, 20, 2, 20);
    match lesson_effect(&row) {
        EffectView::Ready {
            diff,
            ci_low,
            ci_high,
            read_point,
            before,
            after,
        } => {
            assert!(diff < 0.0, "fewer corrections after: {diff}");
            assert!(ci_low <= diff && diff <= ci_high);
            assert_eq!(read_point, 20);
            assert_eq!(before.label, "before");
            assert_eq!((before.k, before.n), (8, 20));
            assert!((before.share - 0.4).abs() < 1e-9);
            assert!(before.window_start.is_some() && before.window_end.is_some());
            assert_eq!(after.label, "after");
            assert_eq!((after.k, after.n), (2, 20));
            assert!((after.share - 0.1).abs() < 1e-9);
            assert!(after.window_start.is_some() && after.window_end.is_some());
        }
        other => panic!("expected Ready at the read point, got {other:?}"),
    }
}

#[test]
fn lesson_effect_distinguishes_missing_computation_from_empty_population() {
    let mut row = lesson_row(0, 0, 0, 0);
    assert!(matches!(
        lesson_effect(&row),
        EffectView::NotEnoughData { .. }
    ));
    row.k_before = None;
    row.n_before = None;
    assert!(matches!(lesson_effect(&row), EffectView::NotComputed));
}

#[test]
fn guard_fallback_is_a_randomised_measure_never_a_before_after_share() {
    let row = guard_row(6, 20, 2, 20);
    match guard_fallback(&row) {
        EffectView::Randomised {
            measure,
            measure_status,
            n_holdback,
            n_treated,
            read_point,
            rd,
            ci_low,
            ci_high,
            detail_endpoint,
        } => {
            assert_eq!(measure, "holdback_estimate");
            assert_eq!(measure_status, "monitoring");
            assert_eq!((n_holdback, n_treated), (20, 20));
            assert_eq!(read_point, 34);
            assert!(rd.is_none() && ci_low.is_none() && ci_high.is_none());
            assert_eq!(detail_endpoint, "/api/steering/guard/effect");
        }
        other => panic!("expected Randomised for a guard question, got {other:?}"),
    }
}

#[tokio::test]
async fn guard_effect_falls_back_without_a_live_steerer() {
    let row = guard_row(6, 20, 2, 20);
    match guard_effect(None, &row).await {
        EffectView::Randomised {
            measure_status,
            rd,
            ci_low,
            ci_high,
            n_holdback,
            n_treated,
            ..
        } => {
            assert_eq!(measure_status, "monitoring");
            assert!(rd.is_none());
            assert!(ci_low.is_none() && ci_high.is_none());
            assert_eq!((n_holdback, n_treated), (20, 20));
        }
        other => panic!("expected Randomised, got {other:?}"),
    }
}
