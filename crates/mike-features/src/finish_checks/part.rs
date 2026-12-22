use crate::api::finish_checks::get_finish_checks;
use crate::base_state::BaseState;
use crate::parts::{FromRef, Part, Route};
use crate::web_base::route_manifest::{Coverage, route};

pub fn part<S>() -> Part<S>
where
    S: Clone + Send + Sync + 'static,
    BaseState: FromRef<S>,
{
    Part {
        routes: vec![Route::new(
            route(
                "GET",
                "/api/improvement/finish-checks",
                Coverage::Exempt {
                    reason: "what sessions had left out when they stopped, for the Improvement page",
                },
            ),
            get_finish_checks,
        )],
        ..Part::named("finish_checks")
    }
}
