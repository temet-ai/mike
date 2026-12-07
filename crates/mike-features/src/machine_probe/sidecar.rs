use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use axum::http::{HeaderMap, header};

use crate::base_state::BaseState;

pub const SIDECAR_RECORD_GAP: Duration = Duration::from_secs(60);
const PREFIX: &str = "proxy-forward/";
const SUFFIX: &str = " health";

fn release_part(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

fn build_part(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

pub fn sidecar_version(user_agent: &str) -> Option<&str> {
    let version = user_agent.strip_prefix(PREFIX)?.strip_suffix(SUFFIX)?;
    let well_formed = match version.split_once('+') {
        Some((release, build)) => release_part(release) && build_part(build),
        None => release_part(version),
    };
    well_formed.then_some(version)
}

#[derive(Default)]
pub struct SidecarThrottle {
    last_millis: AtomicU64,
}

impl SidecarThrottle {
    pub fn global() -> &'static SidecarThrottle {
        static THROTTLE: OnceLock<SidecarThrottle> = OnceLock::new();
        THROTTLE.get_or_init(SidecarThrottle::default)
    }

    pub fn admit(&self, since_start: Duration) -> bool {
        let now = u64::try_from(since_start.as_millis())
            .unwrap_or(u64::MAX)
            .max(1);
        let gap = u64::try_from(SIDECAR_RECORD_GAP.as_millis()).unwrap_or(u64::MAX);
        let last = self.last_millis.load(Ordering::Acquire);
        if last != 0 && now.saturating_sub(last) < gap {
            return false;
        }
        self.last_millis
            .compare_exchange(last, now, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
}

fn since_start() -> Duration {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed()
}

pub fn note_sidecar_with(
    headers: &HeaderMap,
    throttle: &SidecarThrottle,
    since_start: Duration,
    record: impl FnOnce(String),
) -> bool {
    let Some(version) = headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .and_then(sidecar_version)
    else {
        return false;
    };
    if !throttle.admit(since_start) {
        return false;
    }
    record(version.to_owned());
    true
}

pub fn note_sidecar(state: &BaseState, headers: &HeaderMap) {
    let Some(persist) = state.persist().cloned() else {
        return;
    };
    let tracker = state.tracker.clone();
    note_sidecar_with(
        headers,
        SidecarThrottle::global(),
        since_start(),
        |version| {
            tracker.spawn(async move {
                if let Err(error) = persist.record_sidecar(&version).await {
                    tracing::debug!(%error, "sidecar version could not be recorded");
                }
            });
        },
    );
}
