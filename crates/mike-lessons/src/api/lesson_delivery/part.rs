use super::timing::post_timing;
use crate::parts::{Part, Route};
use crate::state::AppState;
use crate::web_base::route_manifest::{Coverage, route};

pub fn part() -> Part<AppState> {
    Part {
        routes: vec![Route::new(
            route(
                "POST",
                "/api/lessons/for-prompt/timing",
                Coverage::Exempt {
                    reason: "the lesson client reports its own elapsed time after each prompt",
                },
            ),
            post_timing,
        )],
        ..Part::named("lesson_delivery")
    }
}
