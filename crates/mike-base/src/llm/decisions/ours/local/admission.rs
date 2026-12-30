use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};

use tokio::sync::{Notify, OnceCell, Semaphore, SemaphorePermit};
use tokio::time::Instant;
use uuid::Uuid;

use super::{DecisionRequest, Lane, LlmError, LocalModel, PROVIDER, Parts, Read, fit};

type Readings = BTreeMap<String, Read>;

struct Way {
    waited: AtomicUsize,
    cleared: Notify,
}

struct InFront<'a>(&'a Way);

impl Drop for InFront<'_> {
    fn drop(&mut self) {
        if self.0.waited.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.0.cleared.notify_waiters();
        }
    }
}

impl Way {
    const fn new() -> Self {
        Self {
            waited: AtomicUsize::new(0),
            cleared: Notify::const_new(),
        }
    }

    fn goes_first(&self) -> InFront<'_> {
        self.waited.fetch_add(1, Ordering::SeqCst);
        InFront(self)
    }

    async fn is_clear(&self) {
        loop {
            let cleared = self.cleared.notified();
            tokio::pin!(cleared);
            cleared.as_mut().enable();
            if self.waited.load(Ordering::SeqCst) == 0 {
                return;
            }
            cleared.await;
        }
    }
}

pub(super) async fn stand_aside(parts: &Parts) {
    if parts.lane == Lane::Waited {
        return;
    }
    let since = Instant::now();
    WAY.is_clear().await;
    parts.stood_aside(since.elapsed());
}

struct Pending {
    model: LocalModel,
    point: String,
    request: DecisionRequest,
    answer: OnceCell<(Uuid, Readings)>,
}

struct Queue {
    callers: Semaphore,
    active: Semaphore,
    pending: Mutex<Vec<Weak<Pending>>>,
}

impl Queue {
    const fn new(slots: usize, backlog: usize) -> Self {
        Self {
            callers: Semaphore::const_new(slots + backlog),
            active: Semaphore::const_new(slots),
            pending: Mutex::new(Vec::new()),
        }
    }

    fn same_call(
        &self,
        model: &LocalModel,
        point: &str,
        request: &DecisionRequest,
    ) -> Arc<Pending> {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        pending.retain(|item| item.strong_count() > 0);
        let same = pending
            .iter()
            .filter_map(Weak::upgrade)
            .find(|item| &item.model == model && item.point == point && &item.request == request);
        same.unwrap_or_else(|| {
            let item = Arc::new(Pending {
                model: model.clone(),
                point: point.to_owned(),
                request: request.clone(),
                answer: OnceCell::new(),
            });
            pending.push(Arc::downgrade(&item));
            item
        })
    }

    async fn run(
        &self,
        model: &LocalModel,
        point: &str,
        request: &DecisionRequest,
        lane: Lane,
        parts: &Parts,
    ) -> Result<Readings, LlmError> {
        let _caller = self.callers.try_acquire().map_err(|_| busy(model, lane))?;
        let _in_front = (lane == Lane::Waited).then(|| WAY.goes_first());
        let job = self.same_call(model, point, request);
        let mut joined = true;
        let start = Instant::now();
        let answer = job
            .answer
            .get_or_try_init(|| async {
                let _permit = self.active.acquire().await.map_err(|_| busy(model, lane))?;
                let _room = room_of_a_call(model, lane, request).await?;
                joined = false;
                parts.waited(start.elapsed());
                let answers = model.every_question(point, request, lane, parts).await?;
                Ok::<_, LlmError>((parts.id, answers))
            })
            .await?;
        if joined {
            parts.waited(start.elapsed());
            parts.joined(answer.0);
        }
        Ok(answer.1.clone())
    }
}

fn busy(model: &LocalModel, lane: Lane) -> LlmError {
    LlmError::ProviderUnavailable {
        model: model.recorded_as.clone(),
        provider: PROVIDER,
        missing: format!("the {lane:?} model queue is full"),
    }
}

static WAY: Way = Way::new();
static INTERACTIVE: Queue = Queue::new(2, 8);
static SOON: Queue = Queue::new(1, 16);
static BACKGROUND: Queue = Queue::new(1, 32);

async fn room_of_a_call(
    model: &LocalModel,
    lane: Lane,
    request: &DecisionRequest,
) -> Result<Option<SemaphorePermit<'static>>, LlmError> {
    if lane != Lane::Background || !fit::needs_the_room_of_a_call(&request.state) {
        return Ok(None);
    }
    let room = SOON.active.acquire().await;
    room.map(Some).map_err(|_| busy(model, lane))
}

pub(super) async fn ask(
    model: &LocalModel,
    point: &str,
    request: &DecisionRequest,
    lane: Lane,
    parts: &Parts,
) -> Result<Readings, LlmError> {
    let queue = match lane {
        Lane::Waited => &INTERACTIVE,
        Lane::Soon => &SOON,
        Lane::Background => &BACKGROUND,
    };
    queue.run(model, point, request, lane, parts).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::SettingsOverlay;
    use serde_json::json;

    #[tokio::test]
    async fn a_long_background_call_takes_the_place_of_a_soon_call_and_never_of_a_waited_one() {
        let model = LocalModel::of(&SettingsOverlay::default());
        let about = |chars: usize| DecisionRequest {
            model: "small-1".to_owned(),
            state: json!({"message": "a".repeat(chars)}),
            questions: BTreeMap::new(),
        };
        let free = || [&SOON, &INTERACTIVE].map(|queue| queue.active.available_permits());
        let usual = room_of_a_call(&model, Lane::Background, &about(8_000)).await;
        assert!(usual.is_ok_and(|room| room.is_none()));
        let waited = room_of_a_call(&model, Lane::Waited, &about(20_000)).await;
        assert!(waited.is_ok_and(|room| room.is_none()));
        let long = room_of_a_call(&model, Lane::Background, &about(20_000)).await;
        assert_eq!(free(), [0, 2]);
        drop(long);
        assert_eq!(free(), [1, 2]);
    }

    #[tokio::test]
    async fn other_calls_go_on_when_the_last_waited_call_has_left() {
        let background = Parts::new(Uuid::new_v4(), Lane::Background);
        let first = WAY.goes_first();
        let second = WAY.goes_first();
        let mut aside = std::pin::pin!(stand_aside(&background));
        assert!(futures::poll!(&mut aside).is_pending());
        stand_aside(&Parts::new(Uuid::new_v4(), Lane::Waited)).await;
        drop(first);
        assert!(futures::poll!(&mut aside).is_pending());
        drop(second);
        assert!(futures::poll!(&mut aside).is_ready());
    }

    #[tokio::test]
    async fn queue_full_refuses_without_waiting_and_releases_cancelled_jobs() {
        let model = LocalModel::of(&SettingsOverlay::default());
        let queue = Queue::new(0, 1);
        let point = "test";
        let request = DecisionRequest {
            model: "small-1".to_owned(),
            state: json!({"message": "work"}),
            questions: BTreeMap::new(),
        };
        let lane = Lane::Waited;
        let parts = Parts::new(Uuid::new_v4(), lane);
        {
            let mut first = std::pin::pin!(queue.run(&model, point, &request, lane, &parts));
            assert!(futures::poll!(&mut first).is_pending());
            let second = queue.run(&model, point, &request, lane, &parts).await;
            assert!(matches!(second, Err(LlmError::ProviderUnavailable { .. })));
        }
        assert_eq!(queue.callers.available_permits(), 1);
        let retained = queue.same_call(&model, point, &request);
        let same = queue.same_call(&model, point, &request);
        assert!(Arc::ptr_eq(&retained, &same));
        let other = queue.same_call(&model, "different", &request);
        assert!(!Arc::ptr_eq(&other, &same));
        let mut changed = model.clone();
        changed.may_leave = !model.may_leave;
        let other = queue.same_call(&changed, point, &request);
        assert!(!Arc::ptr_eq(&other, &same));
        let mut new = request.clone();
        new.state = json!({"message": "different"});
        let other = queue.same_call(&model, point, &new);
        assert!(!Arc::ptr_eq(&other, &same));
    }
}
