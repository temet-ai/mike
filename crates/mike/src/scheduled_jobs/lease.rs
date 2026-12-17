use std::time::Duration;

use super::jobs::Job;
use crate::store::persistence::PersistHandle;
use crate::worker_state::Refusal;

pub(super) async fn holds(
    persist: Option<&PersistHandle>,
    job: &Job,
    tick: Duration,
) -> Result<(), Refusal> {
    match persist {
        Some(persist) if job.leased => match crate::worker_roles::job(job.name) {
            Some(spec) => persist.worker_role_admission(spec, tick).await,
            None => {
                tracing::warn!(
                    job = job.name,
                    "scheduled job: a leased job has no role in the registry; not running it"
                );
                Err(Refusal::cannot_serve("the job has no role in the registry"))
            }
        },
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::jobs::{AUDIT, PROMOTE};
    use super::*;

    #[tokio::test]
    async fn a_per_machine_job_always_holds_its_own_run() {
        assert!(holds(None, &PROMOTE, Duration::from_secs(60)).await.is_ok());
    }

    #[test]
    fn every_leased_job_has_a_role_spec() {
        for job in super::super::jobs::JOBS.iter().filter(|job| job.leased) {
            assert!(
                crate::worker_roles::job(job.name).is_some(),
                "{} has no RoleSpec",
                job.name
            );
        }
    }

    #[tokio::test]
    async fn a_leased_job_without_a_database_runs_unleased() {
        assert!(holds(None, &AUDIT, Duration::from_secs(60)).await.is_ok());
    }
}
