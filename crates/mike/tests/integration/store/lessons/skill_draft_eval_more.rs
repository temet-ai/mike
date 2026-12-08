use super::*;

#[tokio::test]
async fn the_checkout_of_a_draft_is_its_projects_location_on_the_machine() -> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let machine = uuid::Uuid::new_v4();
    mike::store::test_support::seed_machine(fx.handle.pool(), machine).await?;
    let added = fx
        .handle
        .add_location(fx.project_id, machine, "/srv/skill-drafts")
        .await?;
    assert!(added.location().is_some(), "{added:?}");
    assert_eq!(
        fx.handle
            .lessons()
            .skill_draft_checkout(fx.project_id, Some(machine))
            .await?
            .as_deref(),
        Some("/srv/skill-drafts")
    );
    let lessons = || fx.handle.lessons();
    assert_eq!(
        lessons().skill_draft_checkout(-1, Some(machine)).await?,
        None
    );
    assert_eq!(
        lessons().skill_draft_checkout(fx.project_id, None).await?,
        None
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn eval_queries_on_a_closed_pool_are_err() -> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let target = target_for(&fx, "first", 10);
    fx.handle.pool().close().await;
    assert!(
        fx.handle
            .lessons()
            .skill_draft_checkout(1, None)
            .await
            .is_err()
    );
    assert!(
        fx.handle
            .lessons()
            .claim_skill_draft_for_eval()
            .await
            .is_err()
    );
    assert!(
        fx.handle
            .lessons()
            .skill_draft_siblings(fx.project_id, "x", 5)
            .await
            .is_err()
    );
    assert!(
        fx.handle
            .lessons()
            .save_skill_draft_progress(1, &json!({}))
            .await
            .is_err()
    );
    assert!(
        fx.handle
            .lessons()
            .finish_skill_draft_eval(1, true, &json!({}), None)
            .await
            .is_err()
    );
    assert!(
        fx.handle
            .lessons()
            .fail_skill_draft_eval(1, "x", 3, EVALUATOR_VERSION)
            .await
            .is_err()
    );
    assert!(
        fx.handle
            .lessons()
            .previous_rejected_skill_draft(&target)
            .await
            .is_err()
    );
    fx.db.cleanup().await
}
