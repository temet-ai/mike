use std::future::Future;
use std::time::Duration;

use axum::http::{HeaderMap, StatusCode};
use tokio::time::Instant;

use crate::base_state::BaseState;

pub fn client_serves(state: &BaseState, key: &str) -> bool {
    crate::feature_toggles::get_toggle_enabled(&state.in_force.toggles(), key).unwrap_or(false)
}

const DEADLINE: &str = "x-mike-deadline-ms";
const RETURN_MARGIN_MS: i64 = 50;

pub fn time_left(headers: &HeaderMap, now_ms: i64) -> Option<Duration> {
    let deadline = headers.get(DEADLINE)?.to_str().ok();
    let deadline = deadline.and_then(|at| at.parse::<i64>().ok());
    let left = deadline
        .unwrap_or_default()
        .saturating_sub(now_ms)
        .saturating_sub(RETURN_MARGIN_MS);
    Some(Duration::from_millis(
        u64::try_from(left).unwrap_or_default(),
    ))
}

pub async fn by_deadline<T: Send + 'static>(
    deadline: Instant,
    work: impl Future<Output = T> + Send + 'static,
) -> Option<T> {
    tokio::time::timeout_at(deadline, work).await.ok()
}

pub fn require_client_serves(state: &BaseState, key: &str) -> Result<(), StatusCode> {
    if client_serves(state, key) {
        Ok(())
    } else {
        Err(StatusCode::CONFLICT)
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    #[test]
    fn time_left_is_what_the_client_still_waits_less_the_way_back() {
        let left = |deadline: &'static str| {
            let headers = HeaderMap::from_iter([(
                axum::http::HeaderName::from_static(DEADLINE),
                HeaderValue::from_static(deadline),
            )]);
            time_left(&headers, 100)
        };
        assert_eq!(left("300"), Some(Duration::from_millis(150)));
        for over in ["150", "-9223372036854775808", "soon"] {
            assert_eq!(left(over), Some(Duration::ZERO), "{over}");
        }
        assert_eq!(time_left(&HeaderMap::new(), 100), None);
    }
}
