use super::super::situation_test_fixture::{SituationFixture, axes, axis};
use super::LessonSituation;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

async fn refreshed(f: &SituationFixture, lesson: i64) -> anyhow::Result<LessonSituation> {
    f.handle
        .lessons()
        .refresh_lesson_situations(&f.model, &f.embedder_key)
        .await?;
    f.handle
        .lessons()
        .lesson_situations(&f.model)
        .await?
        .into_iter()
        .find(|row| row.lesson_id == lesson)
        .ok_or_else(|| anyhow::anyhow!("no situation for lesson {lesson}"))
}

#[tokio::test]
async fn refresh_lesson_situations_means_are_supply_turn_and_three_earlier_turn_vectors()
-> anyhow::Result<()> {
    let f = SituationFixture::shared().await?;
    let lesson = f.lesson("Run the narrow test first").await?;
    f.judged(lesson, 4, "used", None).await?;
    f.judged(lesson, 1, "ignored", None).await?;
    f.judged(lesson, 0, "used", Some("not_applicable")).await?;
    f.judged(lesson, 3, "corrected_anyway", None).await?;
    f.judged(lesson, 3, "came_back", None).await?;
    let found = refreshed(&f, lesson).await?;
    assert_eq!((found.used_n, found.not_used_n), (1, 2));
    assert_eq!(
        found.used_mean,
        Some(axes(&[(1, 0.25), (2, 0.25), (3, 0.25), (4, 0.25)]))
    );
    assert_eq!(found.not_used_mean, Some(axes(&[(0, 0.75), (1, 0.25)])));
    Ok(())
}

#[tokio::test]
async fn refresh_lesson_situations_other_model_vectors_left_out() -> anyhow::Result<()> {
    let f = SituationFixture::shared().await?;
    let lesson = f.lesson("Never stash in a shared tree").await?;
    f.turn_on_another_model(0).await?;
    f.judged(lesson, 0, "used", None).await?;
    let found = refreshed(&f, lesson).await?;
    assert_eq!((found.used_n, found.used_mean), (1, Some(axis(0))));
    assert_eq!((found.not_used_n, found.not_used_mean), (0, None));
    Ok(())
}

#[tokio::test]
async fn refresh_lesson_situations_newer_verdict_rebuilds_the_row() -> anyhow::Result<()> {
    let f = SituationFixture::shared().await?;
    let lesson = f.lesson("Read the file before editing it").await?;
    f.judged(lesson, 0, "used", None).await?;
    assert_eq!(refreshed(&f, lesson).await?.used_n, 1);
    f.judged(lesson, 1, "ignored", None).await?;
    let found = refreshed(&f, lesson).await?;
    assert_eq!((found.used_n, found.not_used_n), (1, 1));
    Ok(())
}

#[tokio::test]
async fn recent_turn_vectors_returns_newest_three_on_embedder_key() -> anyhow::Result<()> {
    let f = SituationFixture::shared().await?;
    f.turn_on_another_model(4).await?;
    let found = f
        .handle
        .lessons()
        .recent_turn_vectors(f.session, &f.embedder_key, 3)
        .await?;
    assert_eq!(found, vec![axis(4), axis(3), axis(2)]);
    Ok(())
}
