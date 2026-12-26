#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "macos", test))]
mod lsof;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;

use std::net::{SocketAddr, SocketAddrV4};
use std::time::Duration;

use http::HeaderMap;
use tokio::net::TcpStream;

const LOOKUP_LIMIT: Duration = Duration::from_millis(500);
const SESSION_HEADER: &str = "session-id";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SocketEnds {
    pub(super) client: SocketAddrV4,
    pub(super) sidecar: SocketAddrV4,
}

impl SocketEnds {
    pub(crate) fn of(accepted: &TcpStream) -> Option<Self> {
        match (accepted.peer_addr().ok()?, accepted.local_addr().ok()?) {
            (SocketAddr::V4(client), SocketAddr::V4(sidecar)) => Some(Self { client, sidecar }),
            _ => None,
        }
    }
}

pub(crate) async fn find(ends: SocketEnds, session_started_ms: Option<u64>) -> Option<i32> {
    let found = tokio::time::timeout(LOOKUP_LIMIT, platform::find(ends, session_started_ms))
        .await
        .ok()
        .flatten();
    tracing::debug!(client = %ends.client, pid = ?found, "looked up the Codex process of a connection");
    found
}

pub(crate) fn session_started_ms(headers: &HeaderMap) -> Option<u64> {
    let id = headers.get(SESSION_HEADER)?.to_str().ok()?;
    let digits: String = id.trim().chars().filter(|c| *c != '-').collect();
    if digits.len() != 32 || digits.as_bytes().get(12) != Some(&b'7') {
        return None;
    }
    u64::from_str_radix(digits.get(..12)?, 16).ok()
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod platform {
    pub(super) async fn find(_: super::SocketEnds, _: Option<u64>) -> Option<i32> {
        None
    }
}

#[cfg(test)]
mod tests;
