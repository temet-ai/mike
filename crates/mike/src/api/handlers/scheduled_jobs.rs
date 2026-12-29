use super::*;
use crate::scheduled_jobs::{JOBS, JobScope, JobState, JobView, Repeats, build_view, snapshot};
use crate::store::persistence::state::mike_now::WorkerRoleRow;
use crate::store::persistence::state::repeated_failures::{FailingKind, RepeatedFailure};
use uuid::Uuid;

const INERT_AFTER_FAILURES: u32 = 3;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct ScheduledJobsResponse {
    pub(crate) machine_uuid: Option<Uuid>,
    pub(crate) machine_name: Option<String>,
    pub(crate) jobs: Vec<JobView>,
}

async fn host_machine(state: &AppState) -> (Option<Uuid>, Option<String>) {
    let Some(persist) = state.persist() else {
        return (None, None);
    };
    let Some(machine) = persist.host_machine() else {
        return (None, None);
    };
    let name = persist
        .machine_name(machine)
        .await
        .inspect_err(|e| tracing::debug!(error = %e, "scheduled jobs: no machine name to report"))
        .ok()
        .flatten();
    (Some(machine), name)
}

async fn owner_names(state: &AppState, owners: &[(String, Uuid)]) -> Vec<(Uuid, String)> {
    let Some(persist) = state.persist() else {
        return Vec::new();
    };
    let mut machines: Vec<Uuid> = owners.iter().map(|(_, machine)| *machine).collect();
    machines.sort_unstable();
    machines.dedup();
    persist
        .machine_names(&machines)
        .await
        .inspect_err(|e| tracing::debug!(error = %e, "scheduled jobs: no owner machine names"))
        .unwrap_or_default()
}

async fn lease_owners(state: &AppState) -> Vec<(String, Uuid)> {
    let Some(persist) = state.persist() else {
        return Vec::new();
    };
    match persist.list_llm_worker_leases().await {
        Ok(rows) => rows
            .into_iter()
            .filter(|row| row.lease_fresh)
            .map(|row| (row.role, row.machine_uuid))
            .collect(),
        Err(e) => {
            tracing::debug!(error = %e, "scheduled jobs: could not read the job leases");
            Vec::new()
        }
    }
}

fn repeats(failing: &[RepeatedFailure], view: &JobView, here: Option<Uuid>) -> Option<Repeats> {
    let most = failing
        .iter()
        .filter(|row| row.kind == FailingKind::Job && row.name == view.id)
        .find(|row| view.scope == JobScope::OneMachine || row.machine_uuid == here)?
        .passes
        .first()?
        .reasons
        .first()?;
    Some(Repeats {
        times: most.times,
        since: most.since,
    })
}

async fn gather(state: &AppState) -> ScheduledJobsResponse {
    let (machine_uuid, machine_name) = host_machine(state).await;
    let owners = lease_owners(state).await;
    let names = owner_names(state, &owners).await;
    let now = chrono::Utc::now();
    let roles = worker_roles(state).await;
    let mike = crate::mike_state::cache().current();
    let failing = mike.failing.known_at(now).unwrap_or_default();
    let mut jobs = Vec::with_capacity(JOBS.len());
    for job in &JOBS {
        let owner = owners
            .iter()
            .find(|(role, _)| role == job.name)
            .map(|(_, machine)| *machine);
        let mut view = build_view(job, &snapshot(state.persist(), job, now).await, owner, now);
        view.owner_machine_name = view.owner_machine_uuid.and_then(|uuid| {
            names
                .iter()
                .find(|(machine, _)| *machine == uuid)
                .map(|(_, name)| name.clone())
        });
        super::scheduled_jobs_status::fill(&mut view, job, &roles);
        view.repeated = repeats(&failing, &view, machine_uuid);
        jobs.push(view);
    }
    ScheduledJobsResponse {
        machine_uuid,
        machine_name,
        jobs,
    }
}

pub(crate) async fn scheduled_jobs(State(state): State<AppState>) -> Json<ScheduledJobsResponse> {
    Json(gather(&state).await)
}

pub(crate) struct LoopJob {
    pub(crate) enabled_key: &'static str,
    pub(crate) failing: bool,
    pub(crate) view: JobView,
}

pub(crate) async fn loop_job(
    persist: Option<&crate::store::persistence::PersistHandle>,
    name: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> Option<LoopJob> {
    let job = JOBS.iter().find(|job| job.name == name)?;
    let view = build_view(job, &snapshot(persist, job, now).await, None, now);
    Some(LoopJob {
        enabled_key: job.enabled_key,
        failing: view.state == JobState::Failing,
        view,
    })
}

fn job_state(view: &JobView) -> CapabilityState {
    match view.state {
        JobState::Failing if view.consecutive_failures >= INERT_AFTER_FAILURES => {
            CapabilityState::Inert
        }
        JobState::Failing | JobState::Overdue => CapabilityState::Degraded,
        JobState::Off | JobState::Unavailable => CapabilityState::Off,
        JobState::Ok | JobState::NeverRun | JobState::Running => CapabilityState::Active,
    }
}

fn summary(view: &JobView) -> String {
    if !view.detail.is_empty() {
        return view.detail.clone();
    }
    match (view.state, view.last_finished_at) {
        (JobState::Running, _) => "running now".to_owned(),
        (JobState::Ok, Some(at)) => format!(
            "last run finished {} and succeeded; next {}",
            at.format("%Y-%m-%d %H:%M UTC"),
            view.next_run_at.map_or_else(
                || "run unknown".to_owned(),
                |next| next.format("%Y-%m-%d %H:%M UTC").to_string()
            )
        ),
        _ => format!("has not run yet; runs {}", view.schedule),
    }
}

fn worst(states: &[CapabilityState]) -> CapabilityState {
    for wanted in [CapabilityState::Inert, CapabilityState::Degraded] {
        if states.contains(&wanted) {
            return wanted;
        }
    }
    if states.iter().all(|s| *s == CapabilityState::Off) {
        CapabilityState::Off
    } else {
        CapabilityState::Active
    }
}

pub(crate) fn scheduled_jobs_row(views: &[JobView]) -> CapabilityRow {
    let states: Vec<CapabilityState> = views.iter().map(job_state).collect();
    let detail = views
        .iter()
        .map(|view| format!("{}: {}", view.label, summary(view)))
        .collect::<Vec<_>>()
        .join(" | ");
    let fix = views
        .iter()
        .filter(|view| !view.fix.is_empty())
        .map(|view| format!("{}: {}", view.label, view.fix))
        .collect::<Vec<_>>()
        .join(" | ");
    CapabilityRow {
        id: "scheduled_jobs",
        label: "Scheduled jobs",
        state: worst(&states),
        detail,
        fix,
    }
}

pub(crate) async fn scheduled_jobs_capability(state: &AppState) -> CapabilityRow {
    scheduled_jobs_row(&gather(state).await.jobs)
}

async fn worker_roles(state: &AppState) -> Vec<WorkerRoleRow> {
    let Some(persist) = state.persist() else {
        return Vec::new();
    };
    persist
        .read_worker_roles()
        .await
        .inspect_err(|e| tracing::debug!(error = %e, "scheduled jobs: no role status"))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(index: usize, state: JobState, failures: u32) -> JobView {
        let mut v = build_view(
            &JOBS[index],
            &crate::scheduled_jobs::JobStatus::default(),
            None,
            chrono::Utc::now(),
        );
        v.state = state;
        v.consecutive_failures = failures;
        if matches!(state, JobState::Failing | JobState::Overdue) {
            v.detail = format!("{} went wrong", v.label);
            v.fix = "do the thing".to_owned();
        }
        v
    }

    #[test]
    fn healthy_jobs_make_the_row_active_and_list_every_job() {
        let views: Vec<JobView> = (0..JOBS.len())
            .map(|job| match job {
                1 => view(job, JobState::NeverRun, 0),
                2 => view(job, JobState::Running, 0),
                _ => view(job, JobState::Ok, 0),
            })
            .collect();
        let row = scheduled_jobs_row(&views);
        assert_eq!(row.id, "scheduled_jobs");
        assert_eq!(row.state, CapabilityState::Active);
        for job in JOBS.iter() {
            assert!(row.detail.contains(job.label), "{}", row.detail);
        }
        assert!(row.fix.is_empty());
    }

    #[test]
    fn one_failing_job_makes_the_row_degraded_and_names_it_with_its_fix() {
        let views = vec![view(0, JobState::Ok, 0), view(1, JobState::Failing, 1)];
        let row = scheduled_jobs_row(&views);
        assert_eq!(row.state, CapabilityState::Degraded);
        assert!(
            row.detail.contains("Weekly learning audit went wrong"),
            "{}",
            row.detail
        );
        assert!(
            row.fix.contains("Weekly learning audit: do the thing"),
            "{}",
            row.fix
        );
    }

    #[test]
    fn repeated_failures_make_the_row_inert() {
        let views = vec![view(0, JobState::Failing, 3), view(1, JobState::Ok, 0)];
        assert_eq!(scheduled_jobs_row(&views).state, CapabilityState::Inert);
    }

    #[test]
    fn an_overdue_job_makes_the_row_degraded() {
        let views = vec![view(3, JobState::Overdue, 0)];
        assert_eq!(scheduled_jobs_row(&views).state, CapabilityState::Degraded);
    }

    #[test]
    fn the_row_is_off_only_when_every_job_is_off() {
        let all_off = vec![view(0, JobState::Off, 0), view(1, JobState::Off, 0)];
        assert_eq!(scheduled_jobs_row(&all_off).state, CapabilityState::Off);
        let some_off = vec![view(0, JobState::Off, 0), view(1, JobState::Ok, 0)];
        assert_eq!(scheduled_jobs_row(&some_off).state, CapabilityState::Active);
    }

    #[test]
    fn jobs_that_are_not_available_here_never_degrade_the_row() {
        let mixed = vec![view(0, JobState::Unavailable, 4), view(1, JobState::Ok, 0)];
        assert_eq!(scheduled_jobs_row(&mixed).state, CapabilityState::Active);
        let none = vec![
            view(0, JobState::Unavailable, 0),
            view(1, JobState::Unavailable, 0),
        ];
        assert_eq!(scheduled_jobs_row(&none).state, CapabilityState::Off);
    }

    #[test]
    fn a_failing_job_is_never_reported_active() {
        let views = vec![view(2, JobState::Failing, 1)];
        assert_ne!(scheduled_jobs_row(&views).state, CapabilityState::Active);
    }
}
