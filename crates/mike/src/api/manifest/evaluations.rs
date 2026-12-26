use axum::Router;
use axum::routing::{get, post};

use crate::api::{
    decisions_ask, decisions_blocked_dialog, decisions_calibration, decisions_moves,
    decisions_outcome, steering_evaluations,
};
use crate::state::AppState;
use crate::web_base::route_manifest::{Coverage, RouteEntry, route};

pub(super) const ROUTES: &[RouteEntry] = &[
    route(
        "POST",
        "/api/decisions/ask",
        Coverage::Exempt {
            reason: "scripts/docs-agent only: records its decision calls through the decisions recorder",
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
        "POST",
        "/api/decisions/blocked-dialog/shown",
        Coverage::Exempt {
            reason: "called by the mike spawn CLI after it put a dialog's name in its status; no session workflow needs it as a tool",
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
        "/api/decisions/moves",
        Coverage::Exempt {
            reason: "hands a decision to another answerer with the comparison it rests on; done once per move over HTTP, never while investigating a session",
        },
    ),
    route(
        "POST",
        "/api/decisions/records/{id}/outcome",
        Coverage::Exempt {
            reason: "the decision labelling session calls it over HTTP to grade one decision record; investigating sessions only read decisions",
        },
    ),
    route(
        "GET",
        "/api/sessions/{id}/evaluations",
        Coverage::Tool("list_steerer_evaluations"),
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
            "/api/decisions/blocked-dialog/shown",
            post(decisions_blocked_dialog::post_blocked_dialog_shown),
        )
        .route(
            "/api/decisions/calibration",
            get(decisions_calibration::get_calibration),
        )
        .route("/api/decisions/moves", post(decisions_moves::post_move))
        .route(
            "/api/decisions/records/{id}/outcome",
            post(decisions_outcome::post_outcome),
        )
        .route(
            "/api/sessions/{id}/evaluations",
            get(steering_evaluations::list_session_evaluations),
        )
        .route(
            "/api/steering/evaluations/{uuid}/label",
            post(steering_evaluations::label_evaluation),
        )
}
