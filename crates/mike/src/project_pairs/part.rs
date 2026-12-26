use crate::api::handlers::post_project_different;
use crate::parts::{Part, Route};
use crate::state::AppState;
use crate::web_base::route_manifest::{Coverage, route};

pub(crate) fn part() -> Part<AppState> {
    Part {
        routes: vec![Route::new(
            route(
                "POST",
                "/api/projects/{project_path}/different",
                Coverage::Exempt {
                    reason: "the project list says that a suggested pair is two projects; only a person decides that",
                },
            ),
            post_project_different,
        )],
        ..Part::named("project_pairs")
    }
}
