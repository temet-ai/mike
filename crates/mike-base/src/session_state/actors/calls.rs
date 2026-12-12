use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use lru::LruCache;

use super::decide::{Decision, Inputs, Skip, decide};
use super::policy::Policy;
use super::view::SessionView;
use crate::store::persistence::PersistHandle;

pub const FRESH_FOR: Duration = Duration::from_secs(60);
pub const DEFAULT_DAILY_CALL_CAP: i64 = 500;
const CACHED_VIEWS: usize = 8192;

static CAP: AtomicI64 = AtomicI64::new(DEFAULT_DAILY_CALL_CAP);
static LOADING: LazyLock<Mutex<HashSet<i64>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

static VIEWS: LazyLock<Mutex<LruCache<i64, (SessionView, Instant)>>> = LazyLock::new(|| {
    Mutex::new(LruCache::new(
        NonZeroUsize::new(CACHED_VIEWS).unwrap_or(NonZeroUsize::MIN),
    ))
});

pub fn cap() -> i64 {
    CAP.load(Ordering::Relaxed)
}

pub fn set_cap(cap: i64) {
    CAP.store(cap.max(1), Ordering::Relaxed);
}

pub fn refresh_cap(persist: &PersistHandle) {
    if let Some(in_force) = persist.in_force() {
        set_cap(in_force.settings().session_actors_daily_call_cap);
    }
}

pub fn cached(session_id: i64) -> Option<SessionView> {
    let mut views = VIEWS.lock().unwrap_or_else(PoisonError::into_inner);
    match views.get(&session_id) {
        Some((view, at)) if at.elapsed() < FRESH_FOR => Some(view.clone()),
        _ => None,
    }
}

pub fn cached_by_uuid(session_uuid: uuid::Uuid) -> Option<SessionView> {
    let views = VIEWS.lock().unwrap_or_else(PoisonError::into_inner);
    views
        .iter()
        .find(|(_, (view, at))| view.session_uuid == Some(session_uuid) && at.elapsed() < FRESH_FOR)
        .map(|(_, (view, _))| view.clone())
}

pub fn remember(views: impl IntoIterator<Item = SessionView>) {
    let now = Instant::now();
    let mut cache = VIEWS.lock().unwrap_or_else(PoisonError::into_inner);
    for view in views {
        cache.put(view.session_id, (view, now));
    }
}

pub fn forget(session_id: i64) {
    VIEWS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .pop(&session_id);
}

pub fn note_call(session_id: i64) {
    let mut cache = VIEWS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((view, _)) = cache.get_mut(&session_id) {
        view.calls_24h += 1;
    }
}

pub fn over_cap(session_id: i64, actor: &str) -> Option<i64> {
    if !super::counts(actor) {
        return None;
    }
    let calls = cached_calls(session_id)?;
    (calls >= cap()).then_some(calls)
}

fn cached_calls(session_id: i64) -> Option<i64> {
    VIEWS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .peek(&session_id)
        .map(|(view, _)| view.calls_24h)
}

pub async fn views_for(persist: &PersistHandle, session_ids: &[i64]) -> HashMap<i64, SessionView> {
    refresh_cap(persist);
    let mut found = HashMap::new();
    let mut missing = Vec::new();
    for id in session_ids {
        match cached(*id) {
            Some(view) => {
                found.insert(*id, view);
            }
            None => missing.push(*id),
        }
    }
    missing.sort_unstable();
    missing.dedup();
    match persist.actor_views(&missing).await {
        Ok(loaded) => {
            remember(loaded.iter().cloned());
            found.extend(loaded.into_iter().map(|view| (view.session_id, view)));
        }
        Err(error) => {
            tracing::warn!(%error, "session actors: could not load session views; waiting for state");
        }
    }
    found
}

#[derive(Debug, Default)]
pub struct Screen {
    decisions: HashMap<i64, Decision>,
}

impl Screen {
    pub fn decision(&self, session_id: i64) -> Decision {
        self.decisions
            .get(&session_id)
            .copied()
            .unwrap_or(Decision::Skip(Skip::StateUnavailable))
    }

    pub fn acts(&self, session_id: i64) -> bool {
        self.decision(session_id).acts()
    }

    pub fn skipped(&self) -> usize {
        self.decisions.values().filter(|d| !d.acts()).count()
    }
}

pub async fn screen(
    persist: &PersistHandle,
    policy: &Policy,
    inputs: Inputs,
    session_ids: &[i64],
) -> Screen {
    let views = views_for(persist, session_ids).await;
    let screen = screen_views(views.values(), policy, inputs);
    if screen.skipped() > 0 {
        tracing::debug!(
            actor = policy.actor,
            skipped = screen.skipped(),
            "session actors: sessions left alone"
        );
    }
    screen
}

pub fn screen_views<'a>(
    views: impl IntoIterator<Item = &'a SessionView>,
    policy: &Policy,
    inputs: Inputs,
) -> Screen {
    let now = chrono::Utc::now();
    let inputs = Inputs {
        cap: inputs.cap.min(cap()),
        ..inputs
    };
    let decisions = views
        .into_iter()
        .map(|view| (view.session_id, decide(view, policy, inputs, now)))
        .collect();
    Screen { decisions }
}

pub async fn decide_one(persist: &PersistHandle, policy: &Policy, session_id: i64) -> Decision {
    screen(persist, policy, Inputs::with_cap(i64::MAX), &[session_id])
        .await
        .decision(session_id)
}

pub async fn current_view(persist: &PersistHandle, session_id: i64) -> Option<SessionView> {
    refresh_cap(persist);
    match persist.actor_views(&[session_id]).await {
        Ok(views) => {
            if views.is_empty() {
                forget(session_id);
            }
            remember(views.iter().cloned());
            views.into_iter().next()
        }
        Err(error) => {
            forget(session_id);
            tracing::warn!(%error, session_id, "session actors: authoritative state unavailable");
            None
        }
    }
}

pub async fn decide_current(persist: &PersistHandle, policy: &Policy, session_id: i64) -> Decision {
    match current_view(persist, session_id).await {
        Some(view) => decide(&view, policy, Inputs::with_cap(cap()), chrono::Utc::now()),
        None => Decision::Skip(Skip::StateUnavailable),
    }
}

pub fn decide_cached(
    persist: Option<&PersistHandle>,
    policy: &Policy,
    session_id: i64,
) -> Decision {
    match cached(session_id) {
        Some(view) => decide(&view, policy, Inputs::with_cap(cap()), chrono::Utc::now()),
        None => {
            load_later(persist, session_id);
            Decision::Skip(Skip::StateUnavailable)
        }
    }
}

fn load_later(persist: Option<&PersistHandle>, session_id: i64) {
    let Some(persist) = persist.cloned() else {
        return;
    };
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    {
        let mut loading = LOADING.lock().unwrap_or_else(PoisonError::into_inner);
        if loading.len() >= CACHED_VIEWS || !loading.insert(session_id) {
            return;
        }
    }
    runtime.spawn(async move {
        let _views = views_for(&persist, &[session_id]).await;
        LOADING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&session_id);
    });
}

pub fn clear() {
    VIEWS.lock().unwrap_or_else(PoisonError::into_inner).clear();
    set_cap(DEFAULT_DAILY_CALL_CAP);
}

#[cfg(test)]
#[path = "admission_tests.rs"]
mod admission_tests;
