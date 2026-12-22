use super::fixtures::Env;
use crate::store::persistence::wright_repo::WrightPersist as _;

#[tokio::test]
async fn a_pass_that_lost_its_action_stops_before_the_effect() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    env.only("tell_undelivered_senders").await?;
    let stuck = env.stuck_mail(3).await?;
    env.watch("undelivered_mail").await?;
    let web = env.owners.persist.wright();
    let mut item = web.due_wright_actions(10).await?.remove(0);
    let id = web
        .claim_wright_action(&item.remedy, item.problem_id, item.episode_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("the claim was refused"))?;
    env.backdate(id).await?;
    let taken = web.unfinished_wright_actions(120.0, 10).await?;
    assert_eq!((taken.len(), taken[0].fence), (1, 2));
    assert!(web.unfinished_wright_actions(120.0, 10).await?.is_empty());

    item.action_id = Some(id);
    let settled = super::runner::run(&env.owners, &item).await?;
    assert_eq!(settled, Some(super::runner::Settled::TakenOver));
    assert_eq!(env.notices_to(stuck.sender).await?, 0);
    env.cleanup().await
}
