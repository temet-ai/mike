use serde_json::{Value, json};

use super::fixtures_tests::Env;
use super::{Action, dispatch, pass};
use crate::store::persistence::PersistError;
use crate::store::persistence::proxy_repo::ProxyPersist as _;
use crate::store::persistence::web_repo::WebPersist as _;
use crate::store::persistence::wright::remedies::{Claim, PendingAction};

const CHECK: &str = "request_failures";
const KEY: &str = "mailbox_stale_minutes";

async fn stops_after_the_effect(env: &Env, remedy: &str) -> anyhow::Result<(PendingAction, Claim)> {
    let web = env.owners.persist.web();
    let item = web
        .due_wright_actions(10)
        .await?
        .into_iter()
        .find(|item| item.remedy == remedy)
        .ok_or_else(|| anyhow::anyhow!("{remedy} has nothing to do"))?;
    let id = web
        .claim_wright_action(remedy, item.problem_id, item.episode_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("the claim was refused"))?;
    let claim = Claim {
        id,
        fence: item.fence,
    };
    let action =
        Action::from_code(&item.action).ok_or_else(|| anyhow::anyhow!("no such action"))?;
    let halted = |halt| anyhow::anyhow!("{halt:?}");
    let prior = dispatch::prior(&env.owners, &item, action)
        .await
        .map_err(halted)?;
    assert!(web.record_wright_prior(claim, &prior).await?);
    dispatch::apply(&env.owners, &item, action, id, &prior)
        .await
        .map_err(halted)?;
    Ok((item, claim))
}

async fn taken_over_once(env: &Env, remedy: &str) -> anyhow::Result<()> {
    let (_, first) = stops_after_the_effect(env, remedy).await?;
    assert_eq!(pass(&env.owners).await?.verified, 0);
    env.backdate(first.id).await?;
    assert_eq!(pass(&env.owners).await?.verified, 1, "{remedy}");

    let late = json!({"outcome": "late"});
    late_writes_change_nothing(env, first, &late).await?;
    let actions = env.actions(remedy).await?;
    assert_eq!(actions.len(), 1, "{remedy}");
    assert_eq!(
        (actions[0].id, actions[0].state.as_str()),
        (first.id, "verified")
    );
    assert_ne!(actions[0].effect.as_ref(), Some(&late));
    Ok(())
}

async fn late_writes_change_nothing(env: &Env, first: Claim, late: &Value) -> anyhow::Result<()> {
    let web = env.owners.persist.web();
    assert!(!web.wright_action_held(first).await?);
    assert!(!web.record_wright_prior(first, late).await?);
    assert!(!web.mark_wright_applied(first, late).await?);
    assert!(!web.mark_wright_verified(first, late).await?);
    assert_eq!(refused(env, first).await?, None);
    Ok(())
}

async fn refused(env: &Env, claim: Claim) -> Result<Option<bool>, PersistError> {
    env.owners
        .persist
        .web()
        .refuse_wright_action(claim, "failed", "late", 3)
        .await
}

async fn changes_by(env: &Env, action: i64) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM config.change_log WHERE (detail ->> 'wright_action')::bigint = $1",
    )
    .bind(action)
    .fetch_one(env.pool())
    .await?)
}

#[tokio::test]
async fn an_action_taken_over_is_recorded_once() -> anyhow::Result<()> {
    let env = Env::boot().await?;

    env.only("tell_undelivered_senders").await?;
    let stuck = env.stuck_mail(3).await?;
    env.watch("undelivered_mail").await?;
    taken_over_once(&env, "tell_undelivered_senders").await?;
    assert_eq!(env.notices_to(stuck.sender).await?, 3);

    env.remedy_row(
        "set_window",
        "setting",
        "set_setting",
        CHECK,
        json!({"key": KEY, "value": 77}),
    )
    .await?;
    env.only("set_window").await?;
    env.record(CHECK, &["mail lag".to_owned()]).await?;
    taken_over_once(&env, "set_window").await?;
    let action = env.actions("set_window").await?.remove(0);
    assert_eq!(changes_by(&env, action.id).await?, 1);
    let effect = action.effect.unwrap_or(Value::Null);
    assert_eq!(effect["value"], 77);
    assert_eq!(effect["change_ids"].as_array().map(Vec::len), Some(1));

    let rule = env.filter_rule("wright-takeover").await?;
    env.remedy_row(
        "disable_rule",
        "setting",
        "disable_filter_rule",
        CHECK,
        json!({}),
    )
    .await?;
    env.only("disable_rule").await?;
    env.record(CHECK, &[rule.to_string()]).await?;
    taken_over_once(&env, "disable_rule").await?;
    let rules = env.owners.persist.proxy().list_filter_rules().await?;
    assert!(rules.iter().any(|row| row.id == rule && !row.enabled));
    env.cleanup().await
}

#[tokio::test]
async fn a_pass_that_lost_its_action_stops_before_the_effect() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    env.only("tell_undelivered_senders").await?;
    let stuck = env.stuck_mail(3).await?;
    env.watch("undelivered_mail").await?;
    let web = env.owners.persist.web();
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
