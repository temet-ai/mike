use crate::api::prompt_assistant::forward;
use crate::parts::{Part, Route};
use crate::web_base::route_manifest::{Coverage, route};

const FOR_THE_WEB_PAGE: Coverage = Coverage::Exempt {
    reason: "the prompt assistant's chat and status, for the filter workbench and the settings pages",
};

pub fn part<S>() -> Part<S>
where
    S: Clone + Send + Sync + 'static,
{
    Part {
        routes: vec![
            Route::new(
                route("GET", "/api/assistant/health", FOR_THE_WEB_PAGE),
                forward,
            ),
            Route::new(
                route("GET", "/api/assistant/integrations/codex", FOR_THE_WEB_PAGE),
                forward,
            ),
            Route::new(
                route("POST", "/api/assistant/conversations", FOR_THE_WEB_PAGE),
                forward,
            ),
            Route::new(
                route("GET", "/api/assistant/conversations/{id}", FOR_THE_WEB_PAGE),
                forward,
            ),
            Route::new(
                route(
                    "POST",
                    "/api/assistant/conversations/{id}/messages",
                    FOR_THE_WEB_PAGE,
                ),
                forward,
            )
            .waited(),
        ],
        ..Part::named("prompt_assistant")
    }
}
