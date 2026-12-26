use super::get_client_tools;
use crate::parts::{Part, Route};
use crate::web_base::route_manifest::{Coverage, route};

pub fn part<S>() -> Part<S>
where
    S: Clone + Send + Sync + 'static,
{
    Part {
        routes: vec![Route::new(
            route(
                "GET",
                "/api/sessions/{id}/client-tools",
                Coverage::Exempt {
                    reason: "called by mike-mcp before it lists its tools, to leave out those tether already gives the session; a session investigating traffic has no use for it",
                },
            ),
            get_client_tools,
        )],
        ..Part::named("tether_tools")
    }
}
