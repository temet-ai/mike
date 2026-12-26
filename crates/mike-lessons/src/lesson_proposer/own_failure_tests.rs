use super::audience_pass;
use super::decider_stub::{Bench, StubDecider, noul, pick};
use super::no_answer_tests::Fixture;
use super::shape_pass;

#[tokio::test]
async fn lesson_audience_batch_that_is_too_large_is_asked_one_by_one_for_free() -> anyhow::Result<()>
{
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let first = fx.lesson("Run cargo fmt before pushing.").await?;
    let second = fx.lesson("Pull main before a deploy.").await?;
    let decider = StubDecider::refusing_more_than_one_question(|_, _| pick("any")).await;
    let bench = Bench::new(decider.env(&fx.handle)?)?;

    let report = audience_pass::run_pass(&bench.deps()).await;

    assert_eq!((report.decided, report.unanswered), (2, 0), "{report:?}");
    for lesson in [first, second] {
        assert_eq!(fx.audience(lesson).await?.as_deref(), Some("any"));
    }
    assert_eq!(decider.calls().await, 3);
    assert_eq!(fx.maintenance_calls().await?, 2);
    fx.db.cleanup().await
}

#[tokio::test]
async fn lesson_shape_group_that_is_too_large_is_asked_one_by_one() -> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let lessons = [
        fx.lesson("Done means the log is empty.").await?,
        fx.lesson("Merged branches are deleted the same day.")
            .await?,
    ];
    let decider = StubDecider::refusing_more_than_one_question(|_, _| noul(0.9)).await;
    let bench = Bench::new(decider.env(&fx.handle)?)?;

    shape_pass::run_pass(&bench.deps()).await;

    for lesson in lessons {
        assert_eq!(fx.shape(lesson).await?.as_deref(), Some("rule"));
    }
    fx.db.cleanup().await
}

#[tokio::test]
async fn lesson_whose_own_question_is_refused_as_too_large_waits_before_the_next_one()
-> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let lesson = fx.lesson("Run cargo fmt before pushing.").await?;
    let decider = StubDecider::failing_with(413).await;
    let bench = Bench::new(decider.env(&fx.handle)?)?;

    audience_pass::run_pass(&bench.deps()).await;
    audience_pass::run_pass(&bench.deps()).await;

    assert_eq!(fx.audience(lesson).await?, None);
    assert_eq!(decider.calls().await, 1);
    assert_eq!(fx.maintenance_calls().await?, 0);
    fx.db.cleanup().await
}
