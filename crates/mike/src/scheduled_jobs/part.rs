use axum::routing::get;

use crate::api::handlers::scheduled_job_report::get_run_report;
use crate::parts::{Part, Route};
use crate::state::AppState;
use crate::web_base::route_manifest::{Coverage, route};

pub(crate) fn part() -> Part<AppState> {
    Part {
        routes: vec![Route::new(
            route(
                "GET",
                "/api/scheduled-jobs/runs/{id}/report",
                Coverage::Exempt {
                    reason: "The Machines page opens it for the operator; it is a plain text file, and a session reads the job's reasons in /api/mike/state",
                },
            ),
            get(get_run_report),
        )],
        ..Part::named("scheduled_jobs")
    }
}
