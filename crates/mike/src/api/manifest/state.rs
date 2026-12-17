use axum::Router;
use axum::routing::get;

use crate::api::state_routes;
use crate::state::AppState;
use crate::web_base::route_manifest::{Coverage, RouteEntry, route};

const KIT_READS: &str = "read by the ask-kit mike kit's state scripts (state.mjs, measures.mjs, session-actors.mjs) and the SPA; a session reaches it through ask, not an MCP tool";

pub(super) const ROUTES: &[RouteEntry] = &[
    route(
        "GET",
        "/api/sessions/{id}/state",
        Coverage::Exempt { reason: KIT_READS },
    ),
    route(
        "GET",
        "/api/projects/{selector}/state",
        Coverage::Exempt { reason: KIT_READS },
    ),
    route(
        "GET",
        "/api/machines",
        Coverage::Exempt { reason: KIT_READS },
    ),
    route(
        "GET",
        "/api/machines/{name}",
        Coverage::Exempt { reason: KIT_READS },
    ),
    route(
        "GET",
        "/api/mike/state",
        Coverage::Exempt { reason: KIT_READS },
    ),
    route(
        "GET",
        "/api/state/measures",
        Coverage::Exempt { reason: KIT_READS },
    ),
    route(
        "GET",
        "/api/state/project-reviews",
        Coverage::Exempt {
            reason: "read by scripts/memory-review, page by page, for the daily memory review's prompt; a session reads one project's review through that project's state",
        },
    ),
];

pub(super) fn register(router: Router<AppState>) -> Router<AppState> {
    router
        .route(
            "/api/sessions/{id}/state",
            get(state_routes::get_session_state),
        )
        .route(
            "/api/projects/{selector}/state",
            get(state_routes::get_project_state),
        )
        .route("/api/machines", get(state_routes::get_machines))
        .route("/api/machines/{name}", get(state_routes::get_machine))
        .route("/api/mike/state", get(state_routes::get_mike_state))
        .route("/api/state/measures", get(state_routes::get_measures))
        .route(
            "/api/state/project-reviews",
            get(state_routes::get_project_reviews),
        )
}
