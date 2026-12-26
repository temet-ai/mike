use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use dashmap::DashMap;
use tokio::sync::Mutex;
use uuid::Uuid;

use super::{PersistError, PersistHandle};
use crate::llm::LlmRole;
use crate::machine_state::Verdict as MachineVerdict;
use crate::worker_roles::{self, RoleSpec};
use crate::worker_state::{Refusal, Skip};

pub mod gate;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod worker_role_gate;

pub const MIN_LEASE_TIMEOUT: Duration = Duration::from_secs(180);
const TIMEOUT_IN_TICKS: u32 = 3;
const RECHECK_FLOOR: Duration = Duration::from_secs(5);

pub fn lease_timeout(loop_interval: Duration) -> Duration {
    MIN_LEASE_TIMEOUT.max(loop_interval.saturating_mul(TIMEOUT_IN_TICKS))
}

pub fn renew_after(timeout: Duration) -> Duration {
    timeout / 2
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Verdict {
    held: bool,
    fresh_for: Duration,
}

impl Verdict {
    fn claimed(held: bool, timeout: Duration) -> Self {
        let fresh_for = if held {
            renew_after(timeout)
        } else {
            RECHECK_FLOOR
        };
        Self { held, fresh_for }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LeaseHolder {
    pub machine_uuid: Uuid,
    pub age: Duration,
}

fn wait_for_holder(
    holder: Option<&LeaseHolder>,
    machine: Uuid,
    timeout: Duration,
    down: &[Uuid],
) -> Option<Verdict> {
    holder.filter(|h| {
        h.machine_uuid != machine && h.age < timeout && !down.contains(&h.machine_uuid)
    })?;
    Some(Verdict {
        held: false,
        fresh_for: RECHECK_FLOOR,
    })
}

#[derive(Debug, Clone, Copy)]
struct Decision {
    until: Instant,
    held: bool,
}

fn decision_is_fresh(decision: Decision, now: Instant) -> bool {
    now < decision.until
}

#[derive(Debug, Clone, Copy)]
struct Attempt {
    finished: Instant,
    held: Option<bool>,
}

type ClaimGate = Arc<Mutex<Option<Attempt>>>;

#[derive(Debug, Clone, Default)]
pub struct LeaseMemo {
    decisions: Arc<DashMap<&'static str, Decision>>,
    claims: Arc<DashMap<&'static str, ClaimGate>>,
}

impl LeaseMemo {
    fn remembered(&self, role: &'static str, now: Instant) -> Option<bool> {
        let decision = *self.decisions.get(role)?;
        decision_is_fresh(decision, now).then_some(decision.held)
    }

    fn last_held(&self, role: &'static str) -> Option<bool> {
        self.decisions.get(role).map(|decision| decision.held)
    }

    fn remember(&self, role: &'static str, verdict: Verdict, now: Instant) {
        let decision = Decision {
            until: now + verdict.fresh_for,
            held: verdict.held,
        };
        self.decisions.insert(role, decision);
    }

    fn forget(&self, role: &'static str) {
        self.decisions.remove(role);
    }

    #[cfg(test)]
    pub(super) fn forget_all(&self) {
        self.decisions.clear();
    }

    #[cfg(test)]
    pub(super) fn pass_time(&self, by: Duration) {
        for mut decision in self.decisions.iter_mut() {
            decision.until = decision.until.checked_sub(by).unwrap_or(decision.until);
        }
    }

    fn claim_gate(&self, role: &'static str) -> ClaimGate {
        self.claims.entry(role).or_default().clone()
    }

    async fn decide<F, Fut>(&self, role: &'static str, claim: F) -> Option<bool>
    where
        F: FnOnce(Option<bool>) -> Fut,
        Fut: Future<Output = Option<Verdict>>,
    {
        let asked = Instant::now();
        if let Some(held) = self.remembered(role, asked) {
            return Some(held);
        }
        let gate = self.claim_gate(role);
        let mut last = gate.lock().await;
        if let Some(attempt) = *last
            && attempt.finished >= asked
        {
            return attempt.held;
        }
        let verdict = claim(self.last_held(role)).await;
        let finished = Instant::now();
        if let Some(verdict) = verdict {
            self.remember(role, verdict, finished);
        }
        let held = verdict.map(|verdict| verdict.held);
        *last = Some(Attempt { finished, held });
        held
    }
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct WorkerLeaseRow {
    pub role: String,
    pub machine_uuid: Uuid,
    pub heartbeat_at: DateTime<Utc>,
    pub age_secs: f64,
    pub lease_fresh: bool,
}

impl PersistHandle {
    pub async fn executor_admission(&self, spec: &'static RoleSpec) -> Result<(), Refusal> {
        if gate::fenced(self) {
            return Err(Skip::MachineFenced.into());
        }
        if gate::behind(self).await.is_some() {
            return Err(Skip::NewerBuild.into());
        }
        match gate::may_hold(self, spec).await {
            MachineVerdict::Yes => Ok(()),
            MachineVerdict::No(reason) => Err(Refusal::cannot_serve(reason)),
            MachineVerdict::Unknown => Err(Refusal::cannot_serve(
                "this machine's capabilities have not been probed yet",
            )),
        }
    }

    pub async fn may_execute_worker(&self, spec: &'static RoleSpec) -> bool {
        self.executor_admission(spec).await.is_ok()
    }

    pub async fn claim_llm_worker_lease(
        &self,
        role: &str,
        machine: Uuid,
        timeout: Duration,
        down: &[Uuid],
    ) -> Result<bool, PersistError> {
        crate::metrics::time_db("claim_llm_worker_lease", async move {
            let held = sqlx::query_scalar!(
                r#"WITH claimed AS (
                       INSERT INTO llm.worker_leases AS lease (role, machine_uuid, heartbeat_at)
                       VALUES ($1, $2, now())
                       ON CONFLICT (role) DO UPDATE
                          SET machine_uuid = EXCLUDED.machine_uuid,
                              heartbeat_at = now()
                        WHERE lease.machine_uuid = EXCLUDED.machine_uuid
                           OR lease.heartbeat_at < now() - make_interval(secs => $3::float8)
                           OR lease.machine_uuid = ANY($4::uuid[])
                    RETURNING 1
                   )
                   SELECT EXISTS (SELECT 1 FROM claimed) AS "held!""#,
                role,
                machine,
                timeout.as_secs_f64(),
                down,
            )
            .fetch_one(&self.pool)
            .await?;
            Ok(held)
        })
        .await
    }

    pub async fn release_llm_worker_lease(
        &self,
        role: &str,
        machine: Uuid,
    ) -> Result<bool, PersistError> {
        crate::metrics::time_db("release_llm_worker_lease", async move {
            let done = sqlx::query!(
                "DELETE FROM llm.worker_leases WHERE role = $1 AND machine_uuid = $2",
                role,
                machine,
            )
            .execute(&self.pool)
            .await?;
            Ok(done.rows_affected() > 0)
        })
        .await
    }

    pub async fn llm_worker_lease_holder(
        &self,
        role: &str,
    ) -> Result<Option<LeaseHolder>, PersistError> {
        crate::metrics::time_db("llm_worker_lease_holder", async move {
            let row = sqlx::query!(
                r#"SELECT machine_uuid,
                          GREATEST(EXTRACT(EPOCH FROM now() - heartbeat_at), 0)::float8 AS "age_secs!"
                     FROM llm.worker_leases
                    WHERE role = $1"#,
                role,
            )
            .fetch_optional(&self.pool)
            .await?;
            Ok(row.map(|row| LeaseHolder {
                machine_uuid: row.machine_uuid,
                age: Duration::try_from_secs_f64(row.age_secs).unwrap_or(Duration::MAX),
            }))
        })
        .await
    }

    pub async fn list_llm_worker_leases(&self) -> Result<Vec<WorkerLeaseRow>, PersistError> {
        crate::metrics::time_db("list_llm_worker_leases", async move {
            let rows: Vec<WorkerLeaseRow> = sqlx::query_as(
                "SELECT role, holder_machine AS machine_uuid, heartbeat_at,
                        heartbeat_age_secs AS age_secs, lease_fresh
                   FROM state.worker_roles
                  WHERE holder_machine IS NOT NULL
                  ORDER BY role",
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows)
        })
        .await
    }

    pub async fn admit_llm_role(
        &self,
        role: LlmRole,
        loop_interval: Duration,
    ) -> Result<(), Refusal> {
        let Some(spec) = worker_roles::llm(role) else {
            return Ok(());
        };
        if crate::llm::claude::limit::GATE.holding(Instant::now()) {
            if let Some(machine) = self.host_machine() {
                self.hand_back(spec.name, machine, HandBack::Quota).await;
            }
            return Err(Skip::UsageLimited.into());
        }
        self.worker_role_admission(spec, loop_interval).await
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub async fn holds_worker_role(
        &self,
        spec: &'static RoleSpec,
        loop_interval: Duration,
    ) -> bool {
        self.worker_role_admission(spec, loop_interval)
            .await
            .is_ok()
    }

    pub async fn worker_role_admission(
        &self,
        spec: &'static RoleSpec,
        loop_interval: Duration,
    ) -> Result<(), Refusal> {
        let name = spec.name;
        let Some(machine) = self.host_machine() else {
            return Ok(());
        };
        if gate::fenced(self) {
            return Err(Skip::MachineFenced.into());
        }
        if gate::behind(self).await.is_some() {
            self.hand_back(name, machine, HandBack::NewerBuild).await;
            return Err(Skip::NewerBuild.into());
        }
        if let MachineVerdict::No(reason) = gate::may_hold(self, spec).await {
            self.hand_back(name, machine, HandBack::CannotRun).await;
            return Err(Refusal::cannot_serve(reason));
        }
        match self.lease_decision(name, machine, loop_interval).await {
            Some(true) => Ok(()),
            Some(false) => Err(Skip::LeaseHeldElsewhere.into()),
            None => Err(Skip::StateUnavailable.into()),
        }
    }

    pub async fn give_role_back_unanswered(&self, spec: &'static RoleSpec) {
        let failing = crate::llm::link_state::get(crate::llm::link_state::DECISIONS)
            .is_some_and(|link| link.failures > 0);
        if let Some(machine) = self.host_machine()
            && failing
        {
            self.hand_back(spec.name, machine, HandBack::NoAnswers)
                .await;
            self.llm_leases.forget(spec.name);
        }
    }

    async fn hand_back(&self, role: &'static str, machine: Uuid, reason: HandBack) {
        if self.llm_leases.last_held(role) == Some(false) {
            return;
        }
        match self.release_llm_worker_lease(role, machine).await {
            Ok(released) => {
                log_handed_back(role, released, reason);
                self.llm_leases.remember(
                    role,
                    Verdict::claimed(false, RECHECK_FLOOR),
                    Instant::now(),
                );
            }
            Err(error) => tracing::warn!(
                role,
                %error,
                "llm worker lease: could not give the lease back"
            ),
        }
    }

    async fn lease_decision(
        &self,
        role: &'static str,
        machine: Uuid,
        loop_interval: Duration,
    ) -> Option<bool> {
        let timeout = lease_timeout(loop_interval);
        self.llm_leases
            .decide(role, |last_held| {
                self.claim_or_skip(role, machine, timeout, last_held)
            })
            .await
    }

    async fn claim_or_skip(
        &self,
        role: &'static str,
        machine: Uuid,
        timeout: Duration,
        last_held: Option<bool>,
    ) -> Option<Verdict> {
        if last_held != Some(true) {
            let holder = self
                .llm_worker_lease_holder(role)
                .await
                .inspect_err(|error| {
                    tracing::warn!(
                        role,
                        %error,
                        "llm worker lease: could not read the holder; skipping this tick"
                    );
                })
                .ok()?;
            let yielding = gate::yielding_machines(self).await;
            if let Some(wait) = wait_for_holder(holder.as_ref(), machine, timeout, &yielding) {
                return Some(wait);
            }
        }
        let yielding = gate::yielding_machines(self).await;
        match self
            .claim_llm_worker_lease(role, machine, timeout, &yielding)
            .await
        {
            Ok(held) => Some(Verdict::claimed(held, timeout)),
            Err(error) => {
                tracing::warn!(
                    role,
                    %error,
                    "llm worker lease: could not claim or renew; skipping this tick"
                );
                None
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HandBack {
    Quota,
    CannotRun,
    NewerBuild,
    NoAnswers,
}

impl HandBack {
    fn because(self) -> &'static str {
        match self {
            Self::Quota => "this machine is waiting for provider quota",
            Self::CannotRun => "this machine cannot run the role",
            Self::NewerBuild => "a newer build is running on another machine",
            Self::NoAnswers => "mike's own model answered nothing in this machine's last pass",
        }
    }
}

fn log_handed_back(role: &'static str, released: bool, reason: HandBack) {
    if released {
        tracing::info!(
            role,
            "llm worker lease: gave the lease back because {}",
            reason.because()
        );
    }
}
