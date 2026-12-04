use crate::store::models::ThreadLink;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InContext {
    Held,
    NotHeld,
    Unknown,
}

pub fn in_context(session: &str, source: &str, body: &[u8], marker: &str) -> InContext {
    match super::holds_source(session, source) {
        Some(true) => InContext::Held,
        Some(false) => InContext::NotHeld,
        None if carries(body, marker) => InContext::Held,
        None if ThreadLink::from_body(body).is_some_and(|link| link.continues()) => {
            InContext::Unknown
        }
        None => InContext::NotHeld,
    }
}

pub(super) fn carries(body: &[u8], marker: &str) -> bool {
    let needle = marker.as_bytes();
    !needle.is_empty() && body.windows(needle.len()).any(|window| window == needle)
}

#[cfg(test)]
#[path = "in_context_tests.rs"]
mod tests;
