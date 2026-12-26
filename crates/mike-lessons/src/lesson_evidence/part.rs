use crate::api::lesson_filing::{
    decide_topic_merge, file_lesson, list_lesson_changes, list_topic_merge_lessons,
    list_topic_merges,
};
use crate::parts::{FromRef, Part, Route};
use crate::state::AppState;
use crate::web_base::route_manifest::{Coverage, route};

const BY_HAND: Coverage = Coverage::Exempt {
    reason: "the operator's own filing, from the web app only; a session records a lesson with its topic instead",
};
const FOR_THE_PAGE: Coverage = Coverage::Exempt {
    reason: "the history behind a lesson, for the web app; ask-kit's mike kit reads the table",
};

pub fn part<S>() -> Part<S>
where
    S: Clone + Send + Sync + 'static,
    AppState: FromRef<S>,
{
    Part {
        routes: vec![
            Route::new(
                route("POST", "/api/lessons/{id}/filing", BY_HAND),
                file_lesson,
            ),
            Route::new(
                route("GET", "/api/lessons/{id}/changes", FOR_THE_PAGE),
                list_lesson_changes,
            ),
            Route::new(
                route("GET", "/api/lessons/topic-merges", FOR_THE_PAGE),
                list_topic_merges,
            ),
            Route::new(
                route(
                    "GET",
                    "/api/lessons/topic-merges/{id}/lessons",
                    FOR_THE_PAGE,
                ),
                list_topic_merge_lessons,
            ),
            Route::new(
                route("POST", "/api/lessons/topic-merges/{id}/decision", BY_HAND),
                decide_topic_merge,
            ),
        ],
        ..Part::named("lesson_evidence")
    }
}
