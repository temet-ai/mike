use axum::Router;
use axum::routing::{get, post};

use crate::api::client_state;
use crate::state::AppState;
use crate::web_base::route_manifest::{Coverage, RouteEntry, route};

const TETHER_ONLY: &str = "called by tether (temet-ai/mike#631): it reports a session's starts, compactions and late answers, and reads the session's project, context and held blocks before placing a late answer; a session investigating traffic has no use for it";

pub(super) const ROUTES: &[RouteEntry] = &[
    route(
        "POST",
        "/api/sessions/{id}/client-report",
        Coverage::Exempt {
            reason: TETHER_ONLY,
        },
    ),
    route(
        "GET",
        "/api/sessions/{id}/client-state",
        Coverage::Exempt {
            reason: TETHER_ONLY,
        },
    ),
];

pub(super) fn register(router: Router<AppState>) -> Router<AppState> {
    router
        .route(
            "/api/sessions/{id}/client-report",
            post(client_state::post_client_report),
        )
        .route(
            "/api/sessions/{id}/client-state",
            get(client_state::get_client_state),
        )
}
