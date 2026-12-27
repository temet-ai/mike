use std::future::Future;
use std::sync::LazyLock;

use crate::bounded_map::BoundedMap;
use crate::extract::request::TurnOrigin;

const CACHED_SESSIONS_CAP: usize = 4096;

static LAST: LazyLock<BoundedMap<String, String>> =
    LazyLock::new(|| BoundedMap::new(CACHED_SESSIONS_CAP));

struct Serving {
    session: String,
    model: Option<String>,
}

tokio::task_local! {
    static SERVING: Serving;
}

pub async fn within<F: Future>(session: &str, model: Option<&str>, call: F) -> F::Output {
    let serving = Serving {
        session: session.to_owned(),
        model: model.map(str::to_owned),
    };
    SERVING.scope(serving, call).await
}

pub fn serving(session: &str) -> Option<String> {
    SERVING
        .try_with(|serving| {
            (serving.session == session)
                .then(|| serving.model.clone())
                .flatten()
        })
        .ok()
        .flatten()
}

pub fn last(session: &str) -> Option<String> {
    LAST.get(&session.to_owned())
}

pub fn seen(session: &str, (origin, has_agent_id): (&TurnOrigin, bool), model: Option<&str>) {
    let is_agent =
        has_agent_id || matches!(origin, TurnOrigin::Subagent | TurnOrigin::WorkflowSubagent);
    let is_main = matches!(origin, TurnOrigin::Primary | TurnOrigin::PrimaryFirst);
    let session = session.to_owned();
    match model {
        Some(model) if is_main && !is_agent => LAST.insert(session, model.to_owned()),
        _ if is_agent && LAST.get(&session).as_deref() == model => {}
        _ if is_agent || is_main => {
            LAST.remove(&session);
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "client_model_tests.rs"]
mod tests;
