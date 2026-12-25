use crate::analysis::embeddings::{EmbeddingConfig, EmbeddingService};
use crate::lesson_cache::scores::chosen_choice;
use crate::lesson_cache::{Ask, LessonRelevance, LessonSnapshot, SessionAudience, UseWeights};
use crate::lesson_use::Refit;
use crate::lesson_use::bands::{AtFloor, Bands};
use crate::lesson_use::history::JudgedSupply;
use crate::lesson_worker::relevance::refresh;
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

async fn calibration_after_refresh(f: &SituationFixture) -> Option<Option<i64>> {
    let lessons = LessonSnapshot::from_pairs([(
        1,
        vec![("correction".to_owned(), "cache invalidation".to_owned())],
    )]);
    let relevance = LessonRelevance::default();
    let embedder = EmbeddingService::new(&EmbeddingConfig::default());
    refresh(&relevance, &embedder, &f.handle, &lessons).await;
    let candidates: Vec<_> = lessons.for_project(Some(1)).iter().collect();
    let session = uuid::Uuid::new_v4().to_string();
    let ask = Ask {
        session: &session,
        query: "cache invalidation",
        limit: 1,
        audience: SessionAudience::Operator,
        topic_only: None,
    };
    relevance.select(&candidates, ask);
    let choice = chosen_choice(&session, 1)?;
    choice.estimate.map(|estimate| estimate.calibration)
}

#[tokio::test]
async fn refresh_loads_adopted_calibration() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    assert_eq!(calibration_after_refresh(&f).await, Some(None));

    let adopted = f
        .handle
        .lessons()
        .record_use_fit(&fitted(true, 0.001))
        .await?;
    let refused = f
        .handle
        .lessons()
        .record_use_fit(&fitted(false, 0.9))
        .await?;
    assert!(refused > adopted);
    let loaded = f.handle.lessons().adopted_use_calibration().await?;
    let floor = loaded.map(|adopted| (adopted.floor, adopted.weights.score));
    assert_eq!(floor, Some((0.001, 2.0)));
    assert_eq!(calibration_after_refresh(&f).await, Some(Some(adopted)));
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
    sqlx::query("UPDATE memory.supplied_items SET score = 0.2 WHERE lesson_id = $1")
        .bind(lesson)
        .execute(f.handle.pool())
        .await?;
    let read = async || -> anyhow::Result<Vec<JudgedSupply>> {
        let mut judged = f.handle.lessons().judged_lesson_supplies().await?;
        judged.retain(|supply| supply.lesson_id == lesson);
        Ok(judged)
    };
    let uncalled: Vec<_> = read().await?.iter().map(|j| (j.fan, j.by_words)).collect();
    assert_eq!(uncalled, [(None, None)]);
    sqlx::query(
        "INSERT INTO memory.lesson_supply_calls
                (session_id, route, called_at, below_floor, over_budget, jev_held, situation_held,
                 not_yet, no_answer, supplied, reason, semantic_ready)
         SELECT i.session_id, ask.route, i.supplied_at - ask.before, 9, 2, 1, 1, 3, 4, ask.supplied,
                'supplied', false
           FROM memory.supplied_items i,
                (VALUES ('proxy', interval '2 seconds', 1), ('proxy', interval '1 second', 0),
                        ('mod', interval '1 second', 7), ('proxy', interval '-4 seconds', 11),
                        ('proxy', interval '1 hour', 3)) AS ask(route, before, supplied)
          WHERE i.lesson_id = $1",
    )
    .bind(lesson)
    .execute(f.handle.pool())
    .await?;
    let judged = read().await?;
    assert_eq!(judged.len(), 1);
    assert_eq!((judged[0].fan, judged[0].by_jev), (Some(12), false));
    assert!(judged[0].chosen);
    assert_eq!(judged[0].by_words, Some(true));
    Ok(())
}
