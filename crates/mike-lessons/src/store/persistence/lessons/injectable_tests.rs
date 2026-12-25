use crate::store::persistence::lessons::situation_test_fixture::SituationFixture;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

#[tokio::test]
async fn situation_opening_of_a_reviews_text_is_marked_and_a_shape_pass_text_is_not()
-> anyhow::Result<()> {
    let f = SituationFixture::shared().await?;
    let long = f.lesson("Tag the build, and check it").await?;
    let shaped = f.rewritten(long, "Tag the build", "shape_pass").await?;
    let old = f.lesson("Check the packaged binary").await?;
    let new = f
        .rewritten(
            old,
            "On a release build, check the packaged binary",
            "project_review",
        )
        .await?;
    let ids = [long, shaped, old, new];
    let mut found: Vec<_> = f
        .handle
        .lessons()
        .list_project_injectable_lessons()
        .await?
        .into_iter()
        .filter(|row| ids.contains(&row.id))
        .map(|row| (row.id, row.reworded_by_review))
        .collect();
    found.sort_unstable();
    assert_eq!(found, [(shaped, false), (new, true)]);
    Ok(())
}
