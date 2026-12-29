use std::time::Duration;

use chrono::Utc;
use uuid::Uuid;

use super::super::PersistHandle;
use super::gate;
use crate::llm::link_state;
use crate::machine_state::join::join_as;
use crate::machine_state::{Capability, CapabilityRow};
use crate::state_store::LinkRow;
use crate::store::persistence::test_support::{TestDb, TestDbHandle};
use crate::worker_roles::{self, Need, RoleSpec};

mod account;
mod beats;
mod builds;
mod executors;
mod refusals;

const TICK: Duration = Duration::from_secs(60);

static RERANKS: RoleSpec = RoleSpec {
    name: "reranks",
    needs: Need::Reranker,
};

struct Rig {
    db: TestDbHandle,
    base: PersistHandle,
}

impl Rig {
    async fn boot() -> anyhow::Result<Option<Self>> {
        let Some(factory) = TestDb::bootstrap().await? else {
            return Ok(None);
        };
        let db = factory.acquire_isolated().await?;
        let base = db.persist().await?;
        Ok(Some(Self { db, base }))
    }

    async fn machine(&self, host: &str) -> anyhow::Result<PersistHandle> {
        let uuid = Uuid::new_v4();
        let persist = self.base.clone().as_machine(uuid);
        join_as(&persist, uuid, host, &worker_roles::names()).await?;
        Ok(persist)
    }

    async fn setting(&self, key: &str, value: serde_json::Value) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO config.settings (key, value) VALUES ($1, $2)
             ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value",
        )
        .bind(key)
        .bind(value)
        .execute(self.base.pool())
        .await?;
        Ok(())
    }

    async fn holder(&self, role: &str) -> anyhow::Result<Option<Uuid>> {
        Ok(
            sqlx::query_scalar("SELECT machine_uuid FROM llm.worker_leases WHERE role = $1")
                .bind(role)
                .fetch_optional(self.base.pool())
                .await?,
        )
    }

    async fn cleanup(self) -> anyhow::Result<()> {
        self.db.cleanup().await?;
        Ok(())
    }
}

async fn can(persist: &PersistHandle, rows: &[(Capability, bool)]) -> anyhow::Result<()> {
    let rows: Vec<CapabilityRow> = rows
        .iter()
        .map(|(capability, ok)| CapabilityRow::new(*capability, *ok, Some("test".to_owned())))
        .collect();
    persist.record_capabilities(&rows).await?;
    gate::forget_verdicts(persist);
    Ok(())
}

async fn beat_now(persist: &PersistHandle, machine: Uuid, secs_ago: i64) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, started_at, heartbeat_at)
         VALUES ($1, $2, 'shared', now() - interval '1 hour', now() - make_interval(secs => $3))",
    )
    .bind(machine)
    .bind(Uuid::new_v4())
    .bind(f64::from(u32::try_from(secs_ago)?))
    .execute(persist.pool())
    .await?;
    Ok(())
}

async fn age_lease(rig: &Rig, role: &str, secs: i64) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE llm.worker_leases SET heartbeat_at = now() - make_interval(secs => $2) WHERE role = $1",
    )
    .bind(role)
    .bind(f64::from(u32::try_from(secs)?))
    .execute(rig.base.pool())
    .await?;
    Ok(())
}

fn uuid_of(persist: &PersistHandle) -> anyhow::Result<Uuid> {
    persist
        .host_machine()
        .ok_or_else(|| anyhow::anyhow!("the handle has no host machine"))
}

static ROLE: &RoleSpec = &worker_roles::JUDGE_WORKER;

async fn agy_role(rig: &Rig) -> anyhow::Result<()> {
    rig.setting("judge_worker.model", serde_json::json!("agy/gemini-low"))
        .await
}

#[tokio::test]
async fn role_needing_agy_is_not_claimed_by_machine_without_agy() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    agy_role(&rig).await?;
    let without = rig.machine("without-agy").await?;
    can(&without, &[(Capability::AgyCli, false)]).await?;
    assert!(!without.holds_worker_role(ROLE, TICK).await);
    assert_eq!(rig.holder(ROLE.name).await?, None);

    let with = rig.machine("with-agy").await?;
    can(&with, &[(Capability::AgyCli, true)]).await?;
    assert!(with.holds_worker_role(ROLE, TICK).await);
    assert_eq!(rig.holder(ROLE.name).await?, Some(uuid_of(&with)?));
    rig.cleanup().await
}

#[tokio::test]
async fn holder_that_loses_capability_hands_lease_back() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    agy_role(&rig).await?;
    let a = rig.machine("a").await?;
    let b = rig.machine("b").await?;
    can(&a, &[(Capability::AgyCli, true)]).await?;
    can(&b, &[(Capability::AgyCli, true)]).await?;
    assert!(a.holds_worker_role(ROLE, TICK).await);
    assert!(!b.holds_worker_role(ROLE, TICK).await);

    can(&a, &[(Capability::AgyCli, false)]).await?;
    assert!(!a.holds_worker_role(ROLE, TICK).await);
    assert_eq!(rig.holder(ROLE.name).await?, None);

    b.llm_leases.pass_time(super::RECHECK_FLOOR);
    assert!(b.holds_worker_role(ROLE, TICK).await);
    assert_eq!(rig.holder(ROLE.name).await?, Some(uuid_of(&b)?));
    rig.cleanup().await
}

#[tokio::test]
async fn role_stays_unheld_when_every_machine_reads_false() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    agy_role(&rig).await?;
    for host in ["one", "two", "three"] {
        let machine = rig.machine(host).await?;
        can(&machine, &[(Capability::AgyCli, false)]).await?;
        assert!(!machine.holds_worker_role(ROLE, TICK).await);
    }
    assert_eq!(rig.holder(ROLE.name).await?, None);
    rig.cleanup().await
}

#[tokio::test]
async fn role_is_claimed_while_capabilities_unknown() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    agy_role(&rig).await?;
    let fresh = rig.machine("fresh").await?;
    assert!(fresh.holds_worker_role(ROLE, TICK).await);
    let unjoined = Uuid::new_v4();
    sqlx::query("INSERT INTO projects.machines (machine_uuid, name) VALUES ($1, 'unjoined')")
        .bind(unjoined)
        .execute(rig.base.pool())
        .await?;
    let old = rig.base.clone().as_machine(unjoined);
    assert!(!old.holds_worker_role(ROLE, TICK).await);
    assert_eq!(rig.holder(ROLE.name).await?, Some(uuid_of(&fresh)?));
    rig.cleanup().await
}

#[tokio::test]
async fn breaker_open_shorter_than_probe_period_keeps_lease() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    agy_role(&rig).await?;
    let a = rig.machine("a").await?;
    can(&a, &[(Capability::AgyCli, true)]).await?;
    assert!(a.holds_worker_role(ROLE, TICK).await);

    let failing = |minutes| LinkRow {
        failures: 3,
        failing_since: Some(Utc::now() - chrono::Duration::minutes(minutes)),
        ..LinkRow::default()
    };
    link_state::restore(vec![(link_state::provider_key("agy"), failing(5))]);
    gate::forget_verdicts(&a);
    assert!(a.holds_worker_role(ROLE, TICK).await);

    link_state::restore(vec![(link_state::provider_key("agy"), failing(11))]);
    gate::forget_verdicts(&a);
    assert!(!a.holds_worker_role(ROLE, TICK).await);
    assert_eq!(rig.holder(ROLE.name).await?, None);
    rig.cleanup().await
}

async fn chain_machine(
    rig: &Rig,
    host: &str,
    local_ok: bool,
    local_since_minutes: i64,
) -> anyhow::Result<PersistHandle> {
    let machine = rig.machine(host).await?;
    can(
        &machine,
        &[
            (Capability::LocalLlmEndpoint, local_ok),
            (Capability::LocalLlmKey, local_ok),
            (Capability::ClaudeCli, true),
        ],
    )
    .await?;
    sqlx::query(
        "UPDATE projects.machine_capabilities
            SET since = now() - make_interval(mins => $2)
          WHERE machine_uuid = $1 AND capability LIKE '%local_llm'",
    )
    .bind(uuid_of(&machine)?)
    .bind(i32::try_from(local_since_minutes)?)
    .execute(rig.base.pool())
    .await?;
    beat_now(&rig.base, uuid_of(&machine)?, 5).await?;
    Ok(machine)
}

async fn chain_setting(rig: &Rig) -> anyhow::Result<()> {
    rig.setting(
        "side_calls.models",
        serde_json::json!(["local/gemma-4-12b", "claude/haiku"]),
    )
    .await
}

#[tokio::test]
async fn chain_role_moves_to_machine_with_better_first_link() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    chain_setting(&rig).await?;
    let chain = &worker_roles::SIDE_CALL_ROSTER;
    let worse = chain_machine(&rig, "claude-only", false, 60).await?;
    assert!(worse.holds_worker_role(chain, TICK).await);
    let better = chain_machine(&rig, "local", true, 30).await?;

    let worse_uuid = uuid_of(&worse)?;
    let worse = worse.as_machine(worse_uuid);
    assert!(!worse.holds_worker_role(chain, TICK).await);
    assert_eq!(rig.holder(chain.name).await?, None);
    assert!(better.holds_worker_role(chain, TICK).await);
    assert_eq!(rig.holder(chain.name).await?, Some(uuid_of(&better)?));
    rig.cleanup().await
}

#[tokio::test]
async fn chain_role_does_not_move_on_single_probe_flip() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    chain_setting(&rig).await?;
    let chain = &worker_roles::SIDE_CALL_ROSTER;
    let holder = chain_machine(&rig, "claude-only", false, 60).await?;
    assert!(holder.holds_worker_role(chain, TICK).await);
    chain_machine(&rig, "just-flipped", true, 3).await?;

    let holder_uuid = uuid_of(&holder)?;
    let holder = holder.as_machine(holder_uuid);
    assert!(holder.holds_worker_role(chain, TICK).await);
    assert_eq!(rig.holder(chain.name).await?, Some(uuid_of(&holder)?));
    rig.cleanup().await
}

#[tokio::test]
async fn chain_role_ignores_a_model_marked_off() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    chain_setting(&rig).await?;
    let chain = &worker_roles::SIDE_CALL_ROSTER;
    chain_machine(&rig, "local", true, 30).await?;
    let claude_only = chain_machine(&rig, "claude-only", false, 60).await?;
    assert!(!claude_only.holds_worker_role(chain, TICK).await);

    rig.setting(
        "side_calls.models_off",
        serde_json::json!(["local/gemma-4-12b"]),
    )
    .await?;
    let machine = uuid_of(&claude_only)?;
    let claude_only = claude_only.as_machine(machine);
    assert!(claude_only.holds_worker_role(chain, TICK).await);

    rig.setting(
        "side_calls.models_off",
        serde_json::json!(["local/gemma-4-12b", "claude/haiku"]),
    )
    .await?;
    let claude_only = claude_only.as_machine(machine);
    assert!(!claude_only.holds_worker_role(chain, TICK).await);
    rig.cleanup().await
}

#[tokio::test]
async fn lesson_relations_needs_both_models() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    rig.setting(
        "lesson_relations.proposer_model",
        serde_json::json!("claude/sonnet"),
    )
    .await?;
    rig.setting(
        "lesson_relations.adjudicator_model",
        serde_json::json!("agy/gemini-low"),
    )
    .await?;
    let machine = rig.machine("claude-no-agy").await?;
    can(
        &machine,
        &[(Capability::ClaudeCli, true), (Capability::AgyCli, false)],
    )
    .await?;
    assert!(
        !machine
            .holds_worker_role(&worker_roles::LESSON_RELATIONS, TICK)
            .await
    );
    rig.cleanup().await
}

#[tokio::test]
async fn key_limit_403_moves_supply_verdict() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    rig.setting(
        "judge_lessons.model",
        serde_json::json!("google/gemini-3.5-flash-lite"),
    )
    .await?;
    let role = &worker_roles::SUPPLY_VERDICT_MODEL;
    let a = rig.machine("a").await?;
    let b = rig.machine("b").await?;
    can(&a, &[(Capability::OpenRouterKey, true)]).await?;
    can(&b, &[(Capability::OpenRouterKey, true)]).await?;
    assert!(a.holds_worker_role(role, TICK).await);
    assert!(!b.holds_worker_role(role, TICK).await);

    a.record_capabilities(&[CapabilityRow::new(
        Capability::OpenRouterKey,
        false,
        Some("key limit exceeded (403)".to_owned()),
    )])
    .await?;
    assert!(!a.holds_worker_role(role, TICK).await);
    b.llm_leases.pass_time(super::RECHECK_FLOOR);
    assert!(b.holds_worker_role(role, TICK).await);
    assert_eq!(rig.holder(role.name).await?, Some(uuid_of(&b)?));
    rig.cleanup().await
}

#[tokio::test]
async fn quota_refusal_names_the_reason_and_releases_the_owned_role() -> anyhow::Result<()> {
    use crate::llm::LlmRole;
    use crate::worker_state::Skip;

    struct ClearQuota;
    impl Drop for ClearQuota {
        fn drop(&mut self) {
            crate::llm::claude::limit::GATE.answered();
        }
    }
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let machine = rig.machine("quota-refusal").await?;
    let host = machine
        .host_machine()
        .ok_or_else(|| anyhow::anyhow!("missing host"))?;
    let spec =
        worker_roles::llm(LlmRole::Steerer).ok_or_else(|| anyhow::anyhow!("missing role"))?;
    assert!(
        machine
            .claim_llm_worker_lease(spec.name, host, Duration::from_secs(180), &[])
            .await?
    );
    let _clear = ClearQuota;
    crate::llm::claude::limit::GATE.limited(std::time::Instant::now());
    assert_eq!(
        machine.admit_llm_role(LlmRole::Steerer, TICK).await,
        Err(Skip::UsageLimited.into())
    );
    assert_eq!(rig.holder(spec.name).await?, None);
    rig.cleanup().await
}
