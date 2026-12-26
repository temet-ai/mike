use http::{HeaderMap, HeaderValue};

use super::session_started_ms;

fn started(id: &'static str) -> Option<u64> {
    let mut headers = HeaderMap::new();
    headers.insert("session-id", HeaderValue::from_static(id));
    session_started_ms(&headers)
}

#[test]
fn a_version_7_session_id_says_when_the_session_started() {
    assert_eq!(
        started("01a2b20c-7a40-7681-ab4b-aee9e380cbda"),
        Some(0x01a2_b20c_7a40)
    );
}

#[test]
fn any_other_session_id_says_nothing() {
    assert_eq!(started("05e68e12-74f8-424f-8afb-8ffa65f6289a"), None);
    assert_eq!(started("thread-1"), None);
    assert_eq!(session_started_ms(&HeaderMap::new()), None);
}
