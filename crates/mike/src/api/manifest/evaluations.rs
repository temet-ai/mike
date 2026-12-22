use axum::Router;
use axum::routing::{get, post};

use crate::api::{
    decisions_ask, decisions_blocked_dialog, decisions_calibration, decisions_outcome,
    steering_evaluations,
};
use crate::state::AppState;
use crate::web_base::route_manifest::{Coverage, RouteEntry, route};

pub(super) const ROUTES: &[RouteEntry] = &[
    route(
        "POST",
        "/api/decisions/ask",
        Coverage::Exempt {
            reason: "scripts/docs-agent only: records its Jev calls through the decisions recorder",
        },
    ),
    route(
        "POST",
        "/api/decisions/blocked-dialog",
        Coverage::Exempt {
            reason: "called by the mike spawn CLI while delivering a prompt; no session workflow needs it as a tool",
        },
    ),
    route(
        "GET",
        "/api/decisions/calibration",
        Coverage::Exempt {
            reason: "SPA decisions calibration panel on settings/steering; agents read decisions.records through the loop's thread findings",
        },
    ),
    route(
        "POST",
        "/api/decisions/records/{id}/outcome",
        Coverage::Exempt {
            reason: "the Jev labelling session calls it over HTTP to grade one decision record; investigating sessions only read decisions",
        },
    ),
    route(
        "GET",
        "/api/sessions/{id}/evaluations",
        Coverage::Tool("list_steerer_evaluations"),
    ),
    route(
        "GET",
        "/api/steering/evaluation-stats",
        Coverage::Exempt {
            reason: "SPA rollout panel; JC08 eval.rates carries the rates to MCP",
        },
    ),
    route(
        "POST",
        "/api/steering/evaluations/{uuid}/label",
        Coverage::Exempt {
            reason: "operator ground truth; agents must not write gold labels (D2)",
        },
    ),
];

pub(super) fn register(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/api/decisions/ask", post(decisions_ask::post_ask))
        .route(
            "/api/decisions/blocked-dialog",
            post(decisions_blocked_dialog::post_blocked_dialog),
        )
        .route(
            "/api/decisions/calibration",
            get(decisions_calibration::get_calibration),
        )
        .route(
            "/api/decisions/records/{id}/outcome",
            post(decisions_outcome::post_outcome),
        )
        .route(
            "/api/sessions/{id}/evaluations",
            get(steering_evaluations::list_session_evaluations),
        )
        .route(
            "/api/steering/evaluation-stats",
            get(steering_evaluations::get_evaluation_stats),
        )
        .route(
            "/api/steering/evaluations/{uuid}/label",
            post(steering_evaluations::label_evaluation),
        )
}
