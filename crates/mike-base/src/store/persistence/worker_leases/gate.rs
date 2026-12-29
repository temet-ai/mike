use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use chrono::{DateTime, TimeDelta, Utc};
use dashmap::DashMap;
use tokio::sync::Mutex;
use uuid::Uuid;

use super::super::PersistHandle;
use crate::llm::link_state;
use crate::llm::model_ref::ModelRef;
use crate::machine_state::{
    Capabilities, Capability, FENCE_AFTER_SECS, MachineNow, PROBE_PERIOD_SECS, Verdict,
    YieldingMachine,
};
use crate::settings::local_llm::{
    SIDE_CALL_MODELS_KEY, SIDE_CALL_MODELS_OFF_KEY, default_side_call_models, without_marked_off,
};
use crate::worker_roles::{ModelNeed, Need, RoleSpec};

pub const YIELDING_LIST_FOR: Duration = Duration::from_secs(30);
const MACHINES_FOR: Duration = Duration::from_secs(60);
const VERDICT_FOR: Duration = Duration::from_secs(30);
const STABLE_FOR_PROBES: i32 = 2;

#[derive(Default)]
struct FenceLog(AtomicBool);

pub(super) fn fenced(persist: &PersistHandle) -> bool {
    let fenced = persist
        .last_beat_age()
        .is_some_and(|age| age > Duration::from_secs(FENCE_AFTER_SECS));
    let was_fenced = persist.memo::<FenceLog>().0.swap(fenced, Ordering::AcqRel);
    if fenced != was_fenced {
        log_fence(fenced);
    }
    fenced
}

fn log_fence(fenced: bool) {
    if fenced {
        warn_fenced();
    } else {
        info_unfenced();
    }
}

fn warn_fenced() {
    tracing::warn!(
        "this machine's heartbeat has not been written for over {FENCE_AFTER_SECS} s; it holds no worker role until a beat succeeds"
    );
}

fn info_unfenced() {
    tracing::info!("this machine's heartbeat is written again; it may hold worker roles");
}

#[derive(Default)]
struct YieldingList {
    cached: Mutex<Option<(Instant, Arc<Vec<YieldingMachine>>)>>,
    reads: AtomicU64,
}

async fn yielding_list(persist: &PersistHandle) -> Arc<Vec<YieldingMachine>> {
    let memo = persist.memo::<YieldingList>();
    let mut cached = memo.cached.lock().await;
    if let Some((at, list)) = cached.as_ref()
        && at.elapsed() < YIELDING_LIST_FOR
    {
        return list.clone();
    }
    memo.reads.fetch_add(1, Ordering::AcqRel);
    let list = match persist.machines_yielding().await {
        Ok(list) => Arc::new(list),
        Err(error) => {
            tracing::debug!(%error, "llm worker lease: could not read the machines that are down or behind; keeping the last list");
            cached
                .as_ref()
                .map(|(_, list)| list.clone())
                .unwrap_or_default()
        }
    };
    *cached = Some((Instant::now(), list.clone()));
    list
}

pub(super) async fn yielding_machines(persist: &PersistHandle) -> Vec<Uuid> {
    yielding_list(persist)
        .await
        .iter()
        .map(|machine| machine.machine_uuid)
        .collect()
}

#[derive(Default)]
struct BehindLog(AtomicBool);

pub(super) async fn behind(persist: &PersistHandle) -> Option<String> {
    let own = persist.host_machine()?;
    let newest = yielding_list(persist).await.iter().find_map(|machine| {
        (machine.machine_uuid == own && machine.behind)
            .then(|| machine.newest_build_sha.clone().unwrap_or_default())
    });
    let was_behind = persist
        .memo::<BehindLog>()
        .0
        .swap(newest.is_some(), Ordering::AcqRel);
    if newest.is_some() != was_behind {
        log_behind(newest.as_deref());
    }
    newest
}

fn short_sha(sha: &str) -> &str {
    sha.get(..9).unwrap_or(sha)
}

fn log_behind(newest: Option<&str>) {
    match newest {
        Some(newest) => warn_behind(newest),
        None => info_caught_up(),
    }
}

fn warn_behind(newest: &str) {
    let own = short_sha(crate::change_log::current_build().sha);
    let newest = short_sha(newest);
    tracing::warn!(
        own_build = own,
        newest_build = newest,
        "this machine runs build {own} but {newest} is newer and running; it holds no worker role until it runs that build"
    );
}

fn info_caught_up() {
    tracing::info!("this machine runs the newest build again; it may hold worker roles");
}

#[cfg(test)]
pub(crate) fn expire_yielding_list(persist: &PersistHandle) {
    let memo = persist.memo::<YieldingList>();
    if let Ok(mut cached) = memo.cached.try_lock() {
        *cached = None;
    }
}

#[cfg(test)]
pub(crate) fn yielding_list_reads(persist: &PersistHandle) -> u64 {
    persist.memo::<YieldingList>().reads.load(Ordering::Acquire)
}

#[derive(Default)]
struct VerdictMemo(DashMap<&'static str, (Instant, u64, Need, Verdict)>);

#[derive(Default)]
struct VerdictLog(DashMap<&'static str, Verdict>);

#[derive(Default)]
struct MachinesMemo(Mutex<Option<(Instant, Arc<Vec<MachineNow>>)>>);

pub(super) async fn may_hold(persist: &PersistHandle, spec: &'static RoleSpec) -> Verdict {
    if spec.needs == Need::None {
        return Verdict::Yes;
    }
    let version = persist.capabilities_version();
    let memo = persist.memo::<VerdictMemo>();
    if let Some(entry) = memo.0.get(spec.name)
        && entry.0.elapsed() < VERDICT_FOR
        && entry.1 == version
        && entry.2 == spec.needs
    {
        return entry.3.clone();
    }
    let verdict = decide(persist, spec).await;
    memo.0.insert(
        spec.name,
        (Instant::now(), version, spec.needs, verdict.clone()),
    );
    log_change(persist, spec.name, &verdict);
    verdict
}

pub fn forget_verdicts(persist: &PersistHandle) {
    persist.memo::<VerdictMemo>().0.clear();
    let machines = persist.memo::<MachinesMemo>();
    if let Ok(mut cached) = machines.0.try_lock() {
        *cached = None;
    }
}

fn log_change(persist: &PersistHandle, role: &'static str, verdict: &Verdict) {
    let log = persist.memo::<VerdictLog>();
    let previous = log.0.insert(role, verdict.clone());
    if previous.as_ref() != Some(verdict) {
        log_verdict(role, verdict);
    }
}

fn log_verdict(role: &'static str, verdict: &Verdict) {
    match verdict {
        Verdict::No(reason) => info_cannot_run(role, reason),
        Verdict::Yes => info_can_run(role),
        Verdict::Unknown => {}
    }
}

fn info_cannot_run(role: &'static str, reason: &str) {
    tracing::info!(
        role,
        %reason,
        "llm worker lease: this machine cannot run the role, so it does not hold it"
    );
}

fn info_can_run(role: &'static str) {
    tracing::info!(role, "llm worker lease: this machine can run the role");
}

async fn decide(persist: &PersistHandle, spec: &'static RoleSpec) -> Verdict {
    let caps = persist.capabilities().await;
    match spec.needs {
        Need::None => Verdict::Yes,
        Need::Models(needs) => models_verdict(persist, spec.name, &caps, needs).await,
        Need::Chain { key } => chain_verdict(persist, &caps, key).await,
        Need::Embedder => caps.has(Capability::EmbedderEndpoint),
        Need::Reranker => caps.has(Capability::RerankerEndpoint),
        Need::ClaudeCli => caps.claude_cli(),
    }
}

fn probe_period() -> TimeDelta {
    TimeDelta::seconds(i64::try_from(PROBE_PERIOD_SECS).unwrap_or(i64::MAX))
}

fn failing_too_long(link: &str, now: DateTime<Utc>) -> Option<String> {
    let row = link_state::get(link)?;
    let since = row.failing_since?;
    let only_a_call_clears_it = link.starts_with("provider:") || link.starts_with("role:");
    if only_a_call_clears_it
        && row.recent_calls.last().copied().unwrap_or(since) <= now - probe_period() * 2
    {
        return None;
    }
    (since <= now - probe_period()).then(|| {
        format!(
            "{link} has been failing since {}",
            since.format("%Y-%m-%d %H:%M UTC")
        )
    })
}

async fn model_in_force(persist: &PersistHandle, need: &ModelNeed) -> Option<ModelRef> {
    let own = persist
        .setting_value(need.key)
        .await
        .ok()
        .flatten()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default();
    let resolved = crate::llm::provider::resolve(need.tier, own.trim());
    let resolved = resolved.trim();
    (!resolved.is_empty()).then(|| ModelRef::parse(resolved))
}

pub fn model_verdict(
    caps: &Capabilities,
    role: &str,
    model: &ModelRef,
    now: DateTime<Utc>,
) -> Verdict {
    match caps.can_run(model) {
        Verdict::Yes => {}
        other => return other,
    }
    let links = [
        link_state::role_key(role),
        link_state::provider_key(model.provider.as_str()),
    ];
    links
        .iter()
        .find_map(|link| failing_too_long(link, now))
        .map_or(Verdict::Yes, Verdict::No)
}

async fn models_verdict(
    persist: &PersistHandle,
    role: &str,
    caps: &Capabilities,
    needs: &[ModelNeed],
) -> Verdict {
    let now = Utc::now();
    let mut verdict = Verdict::Yes;
    for need in needs {
        let this = match model_in_force(persist, need).await {
            Some(model) => model_verdict(caps, role, &model, now),
            None => Verdict::Unknown,
        };
        verdict = match (verdict, this) {
            (Verdict::No(reason), _) | (_, Verdict::No(reason)) => Verdict::No(reason),
            (Verdict::Unknown, _) | (_, Verdict::Unknown) => Verdict::Unknown,
            _ => Verdict::Yes,
        };
    }
    verdict
}

async fn model_list(persist: &PersistHandle, key: &str) -> Vec<String> {
    let stored = persist.setting_value(key).await.ok().flatten();
    stored
        .as_ref()
        .and_then(|value| value.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::trim).map(str::to_owned))
                .filter(|item| !item.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

async fn chain_models(persist: &PersistHandle, key: &str) -> Vec<String> {
    let mut models = model_list(persist, key).await;
    if key != SIDE_CALL_MODELS_KEY {
        return models;
    }
    if models.is_empty() {
        models = default_side_call_models();
    }
    without_marked_off(
        &models,
        &model_list(persist, SIDE_CALL_MODELS_OFF_KEY).await,
    )
}

pub fn chain_rank(
    caps: &Capabilities,
    models: &[String],
    breaker_now: Option<DateTime<Utc>>,
) -> Option<(usize, ModelRef)> {
    models.iter().enumerate().find_map(|(index, stored)| {
        let model = ModelRef::parse(stored);
        let runnable = caps.can_run(&model) == Verdict::Yes;
        let healthy = breaker_now.is_none_or(|now| {
            failing_too_long(&link_state::side_call_key(&model.format()), now).is_none()
        });
        (runnable && healthy).then_some((index, model))
    })
}

pub fn chain_verdict_among(
    own: &Capabilities,
    own_machine: Option<Uuid>,
    machines: &[MachineNow],
    models: &[String],
    now: DateTime<Utc>,
) -> Verdict {
    if !own.known() {
        return Verdict::Unknown;
    }
    let Some((own_rank, _)) = chain_rank(own, models, Some(now)) else {
        return Verdict::No("this machine can run no link of the side-call chain".to_owned());
    };
    let settled = now - probe_period() * STABLE_FOR_PROBES;
    let better = machines.iter().find_map(|machine| {
        if Some(machine.machine_uuid) == own_machine || !machine.up || !machine.caps_known {
            return None;
        }
        let (rank, model) = chain_rank(machine.capabilities(), models, None)?;
        let since = machine.capabilities().deciding_since(&model)?;
        (rank < own_rank && since <= settled).then(|| (machine.name.clone(), model))
    });
    match better {
        Some((name, model)) => Verdict::No(format!(
            "{name} can run a better side-call link ({model}) and has for 20 minutes"
        )),
        None => Verdict::Yes,
    }
}

async fn machines(persist: &PersistHandle) -> Arc<Vec<MachineNow>> {
    let memo = persist.memo::<MachinesMemo>();
    let mut cached = memo.0.lock().await;
    if let Some((at, list)) = cached.as_ref()
        && at.elapsed() < MACHINES_FOR
    {
        return list.clone();
    }
    let list = match persist.machines_now().await {
        Ok(list) => Arc::new(list),
        Err(error) => {
            tracing::debug!(%error, "llm worker lease: could not read the machines");
            cached
                .as_ref()
                .map(|(_, list)| list.clone())
                .unwrap_or_default()
        }
    };
    *cached = Some((Instant::now(), list.clone()));
    list
}

async fn chain_verdict(persist: &PersistHandle, caps: &Capabilities, key: &str) -> Verdict {
    let models = chain_models(persist, key).await;
    let machines = machines(persist).await;
    chain_verdict_among(caps, persist.host_machine(), &machines, &models, Utc::now())
}

#[test]
fn idle_link_rechecks_after_two_probe_periods_from_last_failure() {
    use crate::state_store::LinkRow;

    let now = Utc::now();
    let due = now + probe_period() * 2;
    for key in [
        link_state::provider_key("test-timeout"),
        link_state::role_key("test-timeout"),
    ] {
        link_state::restore(vec![(
            key.clone(),
            LinkRow {
                failing_since: Some(now - TimeDelta::days(3)),
                recent_calls: vec![now],
                ..LinkRow::default()
            },
        )]);
        assert!(failing_too_long(&key, due - TimeDelta::seconds(1)).is_some());
        assert!(failing_too_long(&key, due).is_none());
        link_state::clear(&key);
    }
}
