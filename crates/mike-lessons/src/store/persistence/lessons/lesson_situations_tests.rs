use super::super::situation_test_fixture::{SituationFixture, axes, axis};
use super::LessonSituation;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

async fn rebuilt(f: &SituationFixture, lesson: i64) -> anyhow::Result<LessonSituation> {
    f.rebuilt().await?;
    f.handle
        .lessons()
        .lesson_situations(&f.model)
        .await?
        .into_iter()
        .find(|row| row.lesson_id == lesson)
        .ok_or_else(|| anyhow::anyhow!("no situation for lesson {lesson}"))
}

#[tokio::test]
async fn situation_means_are_supply_turn_and_three_earlier_turn_vectors() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lesson = f.lesson("Run the narrow test first").await?;
    f.received(lesson, 4, "applied").await?;
    f.received(lesson, 1, "not_applicable").await?;
    f.received(lesson, 0, "not_applicable").await?;
    let found = rebuilt(&f, lesson).await?;
    assert_eq!((found.applied_n, found.beside_n), (1, 2));
    assert_eq!(
        found.applied_mean,
        Some(axes(&[(1, 0.25), (2, 0.25), (3, 0.25), (4, 0.25)]))
    );
    assert_eq!(found.beside_mean, Some(axes(&[(0, 0.75), (1, 0.25)])));
    f.db.cleanup().await
}

#[tokio::test]
async fn situations_leave_out_vectors_of_another_model_and_verdicts_of_any_model()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lesson = f.lesson("Never stash in a shared tree").await?;
    f.turn_on_another_model(0).await?;
    f.received(lesson, 0, "used").await?;
    f.judged(lesson, 1, "ignored", None).await?;
    let found = rebuilt(&f, lesson).await?;
    assert_eq!((found.applied_n, found.applied_mean), (1, Some(axis(0))));
    assert_eq!((found.beside_n, found.beside_mean), (0, None));
    f.db.cleanup().await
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
