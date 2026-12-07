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
use crate::worker_roles::{self, RoleSpec};

const TICK: Duration = Duration::from_secs(60);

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
        let base = PersistHandle::connect(&db.database_url).await?;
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

static ROLE: &RoleSpec = &worker_roles::DECISIONS_LOOP;

async fn agy_role(rig: &Rig) -> anyhow::Result<()> {
    rig.setting("decisions.model", serde_json::json!("agy/gemini-low"))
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

    let b_uuid = uuid_of(&b)?;
    let b = b.as_machine(b_uuid);
    can(&b, &[(Capability::AgyCli, true)]).await?;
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
    rig.setting("judge_lessons.model", serde_json::json!("google/gemini-3.5-flash-lite"))
        .await?;
    let role = &worker_roles::SUPPLY_VERDICT;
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
    let b_uuid = uuid_of(&b)?;
    let b = b.as_machine(b_uuid);
    can(&b, &[(Capability::OpenRouterKey, true)]).await?;
    assert!(b.holds_worker_role(role, TICK).await);
    assert_eq!(rig.holder(role.name).await?, Some(uuid_of(&b)?));
    rig.cleanup().await
}

#[tokio::test]
async fn holder_on_down_machine_does_not_make_others_wait() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let role = &worker_roles::RERANK_NIGHTLY;
    let long = Duration::from_secs(3600);
    let dead = rig.machine("dead").await?;
    can(&dead, &[(Capability::RerankerEndpoint, true)]).await?;
    assert!(dead.holds_worker_role(role, long).await);
    beat_now(&rig.base, uuid_of(&dead)?, 200).await?;
    age_lease(&rig, role.name, 200).await?;

    let alive = rig.machine("alive").await?;
    can(&alive, &[(Capability::RerankerEndpoint, true)]).await?;
    assert!(alive.holds_worker_role(role, long).await);
    assert_eq!(rig.holder(role.name).await?, Some(uuid_of(&alive)?));
    rig.cleanup().await
}

#[tokio::test]
async fn holder_with_late_beat_under_180s_keeps_lease() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let role = &worker_roles::RERANK_NIGHTLY;
    let long = Duration::from_secs(3600);
    let late = rig.machine("late").await?;
    can(&late, &[(Capability::RerankerEndpoint, true)]).await?;
    assert!(late.holds_worker_role(role, long).await);
    beat_now(&rig.base, uuid_of(&late)?, 150).await?;

    let other = rig.machine("other").await?;
    can(&other, &[(Capability::RerankerEndpoint, true)]).await?;
    assert!(!other.holds_worker_role(role, long).await);
    assert_eq!(rig.holder(role.name).await?, Some(uuid_of(&late)?));
    rig.cleanup().await
}

#[tokio::test]
async fn holder_whose_beats_fail_for_120s_stops_holding() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let role = &worker_roles::WORK_REGISTRY;
    let holder = rig.machine("holder").await?;
    holder.set_last_beat_age(Duration::from_secs(10));
    assert!(holder.holds_worker_role(role, TICK).await);
    age_lease(&rig, role.name, 30).await?;

    holder.set_last_beat_age(Duration::from_secs(125));
    assert!(!holder.holds_worker_role(role, TICK).await);
    let still: f64 = sqlx::query_scalar(
        "SELECT EXTRACT(EPOCH FROM now() - heartbeat_at)::float8 FROM llm.worker_leases WHERE role = $1",
    )
    .bind(role.name)
    .fetch_one(rig.base.pool())
    .await?;
    assert!(still >= 29.0, "the fenced holder renewed its lease");

    holder.set_last_beat_age(Duration::from_secs(5));
    assert!(holder.holds_worker_role(role, TICK).await);
    rig.cleanup().await
}

#[tokio::test]
async fn no_beat_yet_is_not_fenced_and_not_down() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let role = &worker_roles::WORK_REGISTRY;
    let starting = rig.machine("starting").await?;
    assert_eq!(starting.last_beat_age(), None);
    assert!(starting.holds_worker_role(role, TICK).await);
    sqlx::query(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier) VALUES ($1, $2, 'shared')",
    )
    .bind(uuid_of(&starting)?)
    .bind(Uuid::new_v4())
    .execute(rig.base.pool())
    .await?;
    assert!(!rig.base.machines_down().await?.contains(&uuid_of(&starting)?));
    rig.cleanup().await
}

#[tokio::test]
async fn down_list_is_read_at_most_once_per_30s() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let other = rig.machine("other").await?;
    for role in [
        &worker_roles::WORK_REGISTRY,
        &worker_roles::SEARCH_EVENTS_USED,
        &worker_roles::SEAT_MEMORY_INDEX,
    ] {
        assert!(other.holds_worker_role(role, TICK).await);
    }
    let me = rig.machine("me").await?;
    for _ in 0..7 {
        for role in [
            &worker_roles::WORK_REGISTRY,
            &worker_roles::SEARCH_EVENTS_USED,
            &worker_roles::SEAT_MEMORY_INDEX,
        ] {
            assert!(!me.holds_worker_role(role, Duration::ZERO).await);
        }
        me.llm_leases.forget_all();
    }
    assert_eq!(gate::down_list_reads(&me), 1);
    rig.cleanup().await
}

#[tokio::test]
async fn old_build_holder_keeps_lease_timeout() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let role = &worker_roles::RERANK_NIGHTLY;
    let long = Duration::from_secs(3600);
    let old = Uuid::new_v4();
    sqlx::query("INSERT INTO projects.machines (machine_uuid, name) VALUES ($1, 'old-build')")
        .bind(old)
        .execute(rig.base.pool())
        .await?;
    sqlx::query(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, started_at)
         VALUES ($1, $2, 'shared', now() - interval '2 hours')",
    )
    .bind(old)
    .bind(Uuid::new_v4())
    .execute(rig.base.pool())
    .await?;
    sqlx::query(
        "INSERT INTO llm.worker_leases (role, machine_uuid, heartbeat_at)
         VALUES ($1, $2, now() - interval '20 minutes')",
    )
    .bind(role.name)
    .bind(old)
    .execute(rig.base.pool())
    .await?;

    let new = rig.machine("new-build").await?;
    can(&new, &[(Capability::RerankerEndpoint, true)]).await?;
    assert!(!new.holds_worker_role(role, long).await);
    assert_eq!(rig.holder(role.name).await?, Some(old));
    rig.cleanup().await
}
