use axum::Router;
use axum::routing::{get, post};

use crate::api::session_proxy_tools;
use crate::state::AppState;
use crate::web_base::route_manifest::{Coverage, RouteEntry, route};

pub(super) const ROUTES: &[RouteEntry] = &[
    route(
        "GET",
        "/api/sessions/{id}/proxy-tools",
        Coverage::Exempt {
            reason: "called by tether to fetch the definition of mike_session_roster, which tether registers in the session from its first request",
        },
    ),
    route(
        "POST",
        "/api/sessions/{id}/proxy-tools/{name}",
        Coverage::Exempt {
            reason: "called by tether to answer the model's mike_session_roster call from mike's roster",
        },
    ),
    route(
        "POST",
        "/api/sessions/{id}/weasel-guard",
        Coverage::Exempt {
            reason: "called by tether to say it guards the session's stream, so the proxy's weasel intercept stands aside for that session",
        },
    ),
];

pub(super) fn register(router: Router<AppState>) -> Router<AppState> {
    router
        .route(
            "/api/sessions/{id}/proxy-tools",
            get(session_proxy_tools::get_proxy_tools),
        )
        .route(
            "/api/sessions/{id}/proxy-tools/{name}",
            post(session_proxy_tools::post_proxy_tool),
        )
        .route(
            "/api/sessions/{id}/weasel-guard",
            post(session_proxy_tools::post_weasel_guard),
        )
}
