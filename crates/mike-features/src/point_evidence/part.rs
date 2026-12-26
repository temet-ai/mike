use crate::api::decisions_ask::post_went_on;
use crate::api::decisions_blind_checks::{
    get_reviewers, get_state, get_tally, get_unanswered, post_draw, post_open,
};
use crate::base_state::BaseState;
use crate::parts::{FromRef, Part, Route};
use crate::web_base::route_manifest::{Coverage, route};

pub fn part<S>() -> Part<S>
where
    S: Clone + Send + Sync + 'static,
    BaseState: FromRef<S>,
{
    Part {
        routes: vec![
            Route::new(
                route(
                    "GET",
                    "/api/decisions/blind-checks",
                    Coverage::Exempt {
                        reason: "how many blind checks each point has",
                    },
                ),
                get_tally,
            ),
            Route::new(
                route(
                    "POST",
                    "/api/decisions/blind-checks",
                    Coverage::Exempt {
                        reason: "draws one decision for the operator to judge, and gives its number and page only",
                    },
                ),
                post_draw,
            ),
            Route::new(
                route(
                    "GET",
                    "/api/decisions/blind-checks/sessions",
                    Coverage::Exempt {
                        reason: "the sessions a blind check can be drawn for",
                    },
                ),
                get_reviewers,
            ),
            Route::new(
                route(
                    "GET",
                    "/api/decisions/blind-checks/open",
                    Coverage::Exempt {
                        reason: "the blind checks without an answer, without their facts",
                    },
                ),
                get_unanswered,
            ),
            Route::new(
                route(
                    "POST",
                    "/api/decisions/blind-checks/{key}/open",
                    Coverage::Exempt {
                        reason: "the facts of one blind check, for mike's own page only",
                    },
                ),
                post_open,
            ),
            Route::new(
                route(
                    "GET",
                    "/api/decisions/blind-checks/{key}/state",
                    Coverage::Exempt {
                        reason: "whether a blind check has a proven answer",
                    },
                ),
                get_state,
            ),
            Route::new(
                route(
                    "POST",
                    "/api/decisions/ask/used",
                    Coverage::Exempt {
                        reason: "scripts/docs-agent says which of mike's answers it went on with",
                    },
                ),
                post_went_on,
            ),
        ],
        ..Part::named("point_evidence")
    }
}
