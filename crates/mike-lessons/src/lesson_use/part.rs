use crate::api::lesson_selection::{get_selection, post_take_back};
use crate::parts::{FromRef, Part, Route};
use crate::state::AppState;
use crate::web_base::route_manifest::{Coverage, route};

pub fn part<S>() -> Part<S>
where
    S: Clone + Send + Sync + 'static,
    AppState: FromRef<S>,
{
    Part {
        routes: vec![
            Route::new(
                route(
                    "GET",
                    "/api/lessons/selection",
                    Coverage::Exempt {
                        reason: "the operator and the decisions page read which fitted model chooses lessons and what each fit showed; a session has no use for it",
                    },
                ),
                get_selection,
            ),
            Route::new(
                route(
                    "POST",
                    "/api/lessons/selection/{id}/take-back",
                    Coverage::Exempt {
                        reason: "the operator takes a fitted lesson model out of force; a session never does",
                    },
                ),
                post_take_back,
            ),
        ],
        ..Part::named("lesson_use")
    }
}
