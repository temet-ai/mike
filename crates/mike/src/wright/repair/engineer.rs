use super::already_fixed::AlreadyFixed;
use super::perf::Perf;
use super::port::{RepairEngineer, RepairJob, RepairRun};
use crate::state::AppState;
use crate::wright::investigate::refusal::REFUSED_BY_API;
use crate::wright::investigate::{
    self, EngineerContext, RunEnd, RunMode, RunRequest, StartRefused,
};

pub(crate) struct InvestigateEngineer {
    state: AppState,
}

impl InvestigateEngineer {
    pub(crate) fn for_state(state: &AppState) -> Self {
        Self {
            state: state.clone(),
        }
    }
}

fn not_started(reason: String) -> RepairRun {
    RepairRun {
        not_started: Some(reason),
        ..RepairRun::default()
    }
}

fn refused(refusal: &StartRefused) -> RepairRun {
    RepairRun {
        occupied: refusal.passes(),
        ..not_started(refusal.to_string())
    }
}

fn ended(end: &RunEnd, output: &Result<serde_json::Value, String>) -> RepairRun {
    if let Err(reason) = output
        && reason.starts_with(REFUSED_BY_API)
    {
        return not_started(reason.clone());
    }
    let failure = match (end, output) {
        (RunEnd::Killed { reason }, _) => Some(format!("the repair run was stopped: {reason}")),
        (RunEnd::Exited { code }, _) if *code != Some(0) => {
            Some(format!("the repair run exited with {code:?}"))
        }
        (_, Err(reason)) => Some(format!("the repair run left no valid output: {reason}")),
        _ => None,
    };
    let perf = output.as_ref().map(Perf::from_output).unwrap_or_default();
    let already_fixed = output.as_ref().ok().and_then(AlreadyFixed::from_output);
    RepairRun {
        failure,
        perf,
        already_fixed,
        ..RepairRun::default()
    }
}

impl RepairEngineer for InvestigateEngineer {
    async fn run_in_worktree(&self, job: &RepairJob) -> RepairRun {
        tracing::info!(
            repair = ?job.repair_id,
            problem = ?job.problem_id,
            finding = ?job.finding_id,
            worktree = %job.worktree.display(),
            "wright repair: starting the engineer run"
        );
        let ctx = match EngineerContext::from_state(&self.state).await {
            Ok(ctx) => ctx,
            Err(reason) => return not_started(reason),
        };
        let mode = RunMode::Repair {
            worktree: job.worktree.clone(),
            agent: job.agent,
        };
        let request = RunRequest {
            problem_id: job.problem_id,
            ..RunRequest::new(mode, job.brief.clone(), job.inputs.clone())
        };
        match investigate::start_run(&ctx, request).await {
            Ok(handle) => {
                let outcome = investigate::wait(handle).await;
                ended(&outcome.end, &outcome.output)
            }
            Err(refusal) => refused(&refusal),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{StartRefused, refused};

    #[test]
    fn refused_start_is_occupied_only_when_the_refusal_passes_by_itself() {
        let busy = refused(&StartRefused::Busy);
        assert!(busy.occupied);
        assert_eq!(
            busy.not_started.as_deref(),
            Some("another engineer run is live")
        );
        assert!(refused(&StartRefused::Overloaded("a build".to_owned())).occupied);

        let broken = refused(&StartRefused::Launch {
            investigation_id: 1,
            reason: "no sandbox".to_owned(),
        });
        assert!(!broken.occupied);
        assert!(broken.not_started.is_some());
    }
}
