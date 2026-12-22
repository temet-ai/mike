use axum::Router;
use axum::routing::get;

use crate::api::interjections;
use crate::state::AppState;
use crate::web_base::route_manifest::{Coverage, RouteEntry, route};

pub(super) const ROUTES: &[RouteEntry] = &[
    route(
        "GET",
        "/api/interjections",
        Coverage::Exempt {
            reason: "read over HTTP by TemeT, temet-work and the ask-kit mike kit to see what a person typed into the sessions they started; a session asks through the kit",
        },
    ),
    route(
        "GET",
        "/api/interjections/weekly",
        Coverage::Exempt {
            reason: "weekly interjection counts per stage beside the sessions started, read over HTTP by TemeT, temet-work and the ask-kit mike kit",
        },
    ),
];

pub(super) fn register(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/api/interjections", get(interjections::list_interjections))
        .route(
            "/api/interjections/weekly",
            get(interjections::weekly_interjections),
        )
}
