use crate::lesson_cache::{LessonRelevance, UseCalibration, UseWeights};
use crate::lesson_use::Refit;
use crate::lesson_use::bands::{AtFloor, Bands};
use crate::store::persistence::lessons::situation_test_fixture::SituationFixture;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

fn fitted(adopted: bool, floor: f64) -> Refit {
    Refit {
        adopted,
        weights: UseWeights {
            score: 2.0,
            ..UseWeights::BUILT_IN
        },
        floor,
        train_rows: 80,
        held_out_rows: 20,
        held_out_log_loss: 0.3,
        in_force_log_loss: 0.4,
        bands: Bands::of(&UseWeights::BUILT_IN, &[]),
        at_floor: AtFloor::of(&UseWeights::BUILT_IN, floor, &[]),
    }
}

#[tokio::test]
async fn refresh_loads_adopted_calibration() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let relevance = LessonRelevance::default();
    let refreshed = async || {
        relevance.replace_outcomes(Vec::new()).await;
        crate::lesson_worker::relevance::refresh_calibration(&relevance, &f.handle).await;
        relevance.calibration()
    };
    assert_eq!(refreshed().await, UseCalibration::BUILT_IN);

    let adopted = f
        .handle
        .lessons()
        .record_use_fit(&fitted(true, 0.2))
        .await?;
    let refused = f
        .handle
        .lessons()
        .record_use_fit(&fitted(false, 0.9))
        .await?;
    assert!(refused > adopted);
    let loaded = refreshed().await;
    assert_eq!((loaded.id, loaded.floor), (Some(adopted), 0.2));
    assert!((loaded.weights.score - 2.0).abs() < f64::EPSILON);
    assert!(f.handle.lessons().newest_use_fit_at().await?.is_some());
    f.db.cleanup().await
}

#[tokio::test]
async fn outcome_counts_return_not_applicable_and_judged_all() -> anyhow::Result<()> {
    let f = SituationFixture::shared().await?;
    let mixed = f.lesson("used once and beside the point once").await?;
    let beside = f.lesson("beside the point").await?;
    f.judged(mixed, 0, "not_applicable", None).await?;
    f.judged(mixed, 1, "used", None).await?;
    f.judged(beside, 0, "ignored", Some("not_applicable"))
        .await?;
    let mut found = f.handle.lessons().lesson_outcomes(&[mixed, beside]).await?;
    found.sort_by_key(|outcome| outcome.lesson_id);
    let counts: Vec<_> = found
        .iter()
        .map(|o| {
            (
                o.lesson_id,
                o.judged,
                o.used,
                o.ignored,
                o.not_applicable,
                o.judged_all,
            )
        })
        .collect();
    assert_eq!(counts, [(mixed, 1, 1, 0, 0, 1), (beside, 0, 0, 0, 1, 1)]);
    Ok(())
}

#[tokio::test]
async fn judged_supply_without_a_recorded_fan_takes_it_from_the_call_that_supplied_it()
-> anyhow::Result<()> {
    let f = SituationFixture::shared().await?;
    let lesson = f.lesson("asked with four others").await?;
    f.judged(lesson, 0, "used", None).await?;
    sqlx::query("UPDATE memory.supplied_items SET score = 0.4 WHERE lesson_id = $1")
        .bind(lesson)
        .execute(f.handle.pool())
        .await?;
    sqlx::query(
        "INSERT INTO memory.lesson_supply_calls
                (session_id, route, called_at, below_floor, over_budget, jev_held, situation_held,
                 supplied, reason)
         SELECT i.session_id, 'mod', i.supplied_at - ago.before, 9, 2, 1, 1, ago.supplied,
                'supplied'
           FROM memory.supplied_items i,
                (VALUES (interval '2 seconds', 1), (interval '1 second', 0),
                        (interval '1 hour', 3)) AS ago(before, supplied)
          WHERE i.lesson_id = $1",
    )
    .bind(lesson)
    .execute(f.handle.pool())
    .await?;
    let mut judged = f.handle.lessons().judged_lesson_supplies().await?;
    judged.retain(|supply| supply.lesson_id == lesson);
    assert_eq!(judged.len(), 1);
    assert_eq!((judged[0].fan, judged[0].by_jev), (Some(5), false));
    assert!(judged[0].chosen);
    Ok(())
}
