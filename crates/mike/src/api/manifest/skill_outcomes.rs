use axum::Router;
use axum::routing::post;

use crate::api::skill_outcomes;
use crate::state::AppState;
use crate::web_base::route_manifest::{Coverage, RouteEntry, route};

pub(super) const ROUTES: &[RouteEntry] = &[route(
    "POST",
    "/api/learning/skill-outcomes",
    Coverage::Exempt {
        reason: "meant for the learning promoter to record how each shipped skill did in live use; the promoter writes those rows to the database itself, so nothing posts here now; read them through memory.skill_evidence_v",
    },
)];

pub(super) fn register(router: Router<AppState>) -> Router<AppState> {
    router.route(
        "/api/learning/skill-outcomes",
        post(skill_outcomes::post_skill_outcomes),
    )
}
