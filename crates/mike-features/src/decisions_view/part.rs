use crate::api::decisions_points::{
    delete_review, get_export, get_model_runs, get_point, get_points, get_record, get_records,
    get_retired, post_review,
};
use crate::parts::{FromRef, Part, Route};
use crate::state::AppState;
use crate::web_base::route_manifest::{Coverage, RouteEntry, route};

const PAGE: Coverage = Coverage::Exempt {
    reason: "the web UI's Decisions page; a session that asks about its own decisions goes through ask",
};
const REVIEW: Coverage = Coverage::Exempt {
    reason: "a person marks a mistake on the Decisions page; sessions must not write reviews",
};

fn page(path: &'static str) -> RouteEntry {
    route("GET", path, PAGE)
}

pub fn part<S>() -> Part<S>
where
    S: Clone + Send + Sync + 'static,
    AppState: FromRef<S>,
{
    Part {
        routes: vec![
            Route::new(page("/api/decisions/points"), get_points),
            Route::new(page("/api/decisions/points/{point}"), get_point),
            Route::new(page("/api/decisions/points/{point}/records"), get_records),
            Route::new(page("/api/decisions/records/{id}"), get_record),
            Route::new(page("/api/decisions/retired"), get_retired),
            Route::new(page("/api/decisions/model-runs"), get_model_runs),
            Route::new(page("/api/decisions/export"), get_export).waited(),
            Route::new(
                route("POST", "/api/decisions/records/{id}/review", REVIEW),
                post_review,
            ),
            Route::new(
                route("DELETE", "/api/decisions/records/{id}/review", REVIEW),
                delete_review,
            ),
        ],
        ..Part::named("decisions_view")
    }
}
