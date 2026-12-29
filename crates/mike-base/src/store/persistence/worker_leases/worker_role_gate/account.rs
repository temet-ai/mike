use super::{ROLE, Rig, TICK, can, uuid_of};
use crate::machine_state::Capability;
use crate::store::persistence::worker_leases::RECHECK_FLOOR;
use crate::worker_roles::{self, Need, RoleSpec};

#[tokio::test]
async fn a_refused_account_moves_claude_roles_until_it_is_accepted_again() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    rig.setting("judge_worker.model", serde_json::json!("claude/sonnet"))
        .await?;
    let by_cli = worker_roles::names()
        .into_iter()
        .filter_map(|name| worker_roles::spec(name))
        .find(|spec| spec.needs == Need::ClaudeCli)
        .ok_or_else(|| anyhow::anyhow!("no role needs the claude CLI"))?;
    let roles: [&'static RoleSpec; 2] = [ROLE, by_cli];
    let refused = rig.machine("refused").await?;
    let healthy = rig.machine("healthy").await?;
    for machine in [&refused, &healthy] {
        can(machine, &[(Capability::ClaudeCli, true)]).await?;
    }
    for role in roles {
        assert!(refused.holds_worker_role(role, TICK).await, "{}", role.name);
        assert!(!healthy.holds_worker_role(role, TICK).await);
    }

    can(&refused, &[(Capability::ClaudeAccount, false)]).await?;
    healthy.llm_leases.pass_time(RECHECK_FLOOR);
    for role in roles {
        assert!(!refused.holds_worker_role(role, TICK).await);
        assert!(healthy.holds_worker_role(role, TICK).await);
        assert_eq!(rig.holder(role.name).await?, Some(uuid_of(&healthy)?));
    }

    can(&refused, &[(Capability::ClaudeAccount, true)]).await?;
    can(&healthy, &[(Capability::ClaudeAccount, false)]).await?;
    refused.llm_leases.pass_time(RECHECK_FLOOR);
    for role in roles {
        assert!(!healthy.holds_worker_role(role, TICK).await);
        assert!(refused.holds_worker_role(role, TICK).await);
        assert_eq!(rig.holder(role.name).await?, Some(uuid_of(&refused)?));
    }
    rig.cleanup().await
}
