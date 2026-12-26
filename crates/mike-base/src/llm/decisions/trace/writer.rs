use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use tokio::sync::Notify;

use super::application::EffectRow;
use super::entry::Entry;
use super::store;
use crate::store::persistence::{PersistError, PersistHandle};

const MOST_WAITING: usize = 2_000;
const TRIES: u32 = 5;
const FIRST_WAIT: Duration = Duration::from_millis(500);
const SOON: Duration = Duration::from_millis(250);
const COUNTS_EVERY: Duration = Duration::from_secs(60);
const NO_SUCH_QUESTION: &str = "the decision asked no such question";

pub enum Work {
    Attempt(Box<Entry>),
    Effects {
        point: &'static str,
        rows: Vec<EffectRow>,
    },
    PassedOver {
        point: String,
        reason: String,
        times: i64,
    },
}

impl Work {
    fn point(&self) -> &str {
        match self {
            Self::Attempt(entry) => &entry.opportunity.point,
            Self::Effects { point, .. } => point,
            Self::PassedOver { point, .. } => point,
        }
    }

    fn what(&self) -> &'static str {
        match self {
            Self::Attempt(_) => "attempt",
            Self::Effects { .. } => "effect",
            Self::PassedOver { .. } => "passed_over",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Gap {
    pub lost: i64,
    pub first_at: DateTime<Utc>,
    pub last_at: DateTime<Utc>,
}

pub type GapKey = (String, &'static str, String);

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Work>,
    counts: BTreeMap<(String, String), i64>,
    counted_at: Option<Instant>,
    gaps: BTreeMap<GapKey, Gap>,
    writing: bool,
}

#[derive(Default)]
struct Trail {
    queue: Mutex<Queue>,
    idle: Notify,
}

impl Trail {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn may_start(&self) -> bool {
        let mut queue = self.lock();
        let may = !queue.writing && !queue.waiting.is_empty();
        queue.writing |= may;
        may
    }

    fn is_idle(&self) -> bool {
        let queue = self.lock();
        queue.waiting.is_empty() && queue.counts.is_empty() && !queue.writing
    }
}

impl Queue {
    fn counts_are_due(&self) -> bool {
        self.counted_at
            .is_none_or(|at| at.elapsed() >= COUNTS_EVERY)
    }

    fn queue_counts(&mut self) {
        if self.counts.is_empty() {
            return;
        }
        self.counted_at = Some(Instant::now());
        for ((point, reason), times) in std::mem::take(&mut self.counts) {
            self.waiting.push_back(Work::PassedOver {
                point,
                reason,
                times,
            });
        }
    }

    fn lose(&mut self, point: &str, what: &'static str, why: &str, lost: i64) {
        let now = Utc::now();
        let key = (point.to_owned(), what, why.to_owned());
        let gap = self.gaps.entry(key).or_insert(Gap {
            lost: 0,
            first_at: now,
            last_at: now,
        });
        gap.lost += lost;
        gap.last_at = now;
    }
}

pub fn put(persist: &PersistHandle, work: Work) {
    let trail = persist.memo::<Trail>();
    {
        let mut queue = trail.lock();
        if queue.waiting.len() >= MOST_WAITING {
            tracing::error!(
                point = work.point(),
                what = work.what(),
                "decisions: the capture queue is full; a row is lost"
            );
            queue.lose(work.point(), work.what(), "the queue was full", 1);
            return;
        }
        queue.waiting.push_back(work);
    }
    start(persist, trail);
}

fn start(persist: &PersistHandle, trail: Arc<Trail>) {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    if trail.may_start() {
        let writing = Writing { trail, over: false };
        runtime.spawn(drain(persist.background(), writing));
    }
}

struct Writing {
    trail: Arc<Trail>,
    over: bool,
}

impl Drop for Writing {
    fn drop(&mut self) {
        if !self.over {
            self.trail.lock().writing = false;
        }
        self.trail.idle.notify_waiters();
    }
}

impl Writing {
    fn next(&self) -> Option<Work> {
        self.trail.lock().waiting.pop_front()
    }

    fn lose(&self, work: &Work, why: &str, lost: i64) {
        tracing::error!(
            why,
            lost,
            point = work.point(),
            what = work.what(),
            "decisions: a capture row is lost"
        );
        self.trail.lock().lose(work.point(), work.what(), why, lost);
    }

    fn ends(&mut self) -> bool {
        let mut queue = self.trail.lock();
        if queue.waiting.is_empty() {
            queue.writing = false;
            self.over = true;
        }
        self.over
    }
}

async fn drain(persist: PersistHandle, mut writing: Writing) {
    loop {
        while let Some(work) = writing.next() {
            match write(&persist, &work).await {
                Ok(0) => {}
                Ok(unknown) => writing.lose(&work, NO_SUCH_QUESTION, unknown),
                Err(error) => writing.lose(&work, &why(&error), 1),
            }
        }
        report_gaps(&persist, &writing.trail).await;
        if writing.ends() {
            return;
        }
    }
}

fn why(error: &PersistError) -> String {
    match error {
        PersistError::Database(sqlx::Error::Database(refused)) => match refused.constraint() {
            Some(constraint) => format!("the database refused it: {constraint}"),
            None => format!("the database refused it: {}", refused.message()),
        },
        _ => "the database could not be reached".to_owned(),
    }
}

fn worth_another_try(error: &PersistError) -> bool {
    match error {
        PersistError::Database(sqlx::Error::Database(refused)) => {
            refused.code().is_some_and(|code| {
                ["40", "53", "55", "57", "08"]
                    .iter()
                    .any(|c| code.starts_with(c))
            })
        }
        PersistError::Database(_) => true,
        _ => false,
    }
}

async fn write(persist: &PersistHandle, work: &Work) -> Result<i64, PersistError> {
    let mut wait = FIRST_WAIT;
    let mut tried = 1;
    loop {
        match once(persist, work).await {
            Err(error) if tried < TRIES && worth_another_try(&error) => {
                tracing::warn!(%error, point = work.point(), tried, "decisions: writing a capture row failed; trying again");
                tokio::time::sleep(wait).await;
                wait *= 2;
                tried += 1;
            }
            done => return done,
        }
    }
}

async fn once(persist: &PersistHandle, work: &Work) -> Result<i64, PersistError> {
    match work {
        Work::Attempt(entry) => store::write_entries(persist, std::slice::from_ref(entry))
            .await
            .map(|_| 0),
        Work::Effects { rows, .. } => store::write_effects(persist, rows).await,
        Work::PassedOver {
            point,
            reason,
            times,
        } => store::write_passed_over(persist, (point, reason), *times)
            .await
            .map(|()| 0),
    }
}

async fn report_gaps(persist: &PersistHandle, trail: &Trail) {
    let gaps = std::mem::take(&mut trail.lock().gaps);
    if gaps.is_empty() {
        return;
    }
    if let Err(error) = store::write_gaps(persist, &gaps).await {
        tracing::warn!(%error, "decisions: the lost capture rows could not be counted yet");
        let mut queue = trail.lock();
        for (key, gap) in gaps {
            let held = queue.gaps.entry(key).or_insert(Gap { lost: 0, ..gap });
            held.lost += gap.lost;
            held.first_at = held.first_at.min(gap.first_at);
        }
    }
}

pub fn passed_over(persist: &PersistHandle, point: &str, reason: &str, times: usize) {
    let Some(times) = i64::try_from(times).ok().filter(|times| *times > 0) else {
        return;
    };
    let trail = persist.memo::<Trail>();
    {
        let mut queue = trail.lock();
        let counted = (point.to_owned(), reason.to_owned());
        *queue.counts.entry(counted).or_default() += times;
        if !queue.counts_are_due() {
            return;
        }
        queue.queue_counts();
    }
    start(persist, trail);
}

pub fn waiting(persist: &PersistHandle) -> usize {
    persist.memo::<Trail>().lock().waiting.len()
}

async fn until_idle(persist: &PersistHandle, before: impl Fn(&Trail)) {
    let trail = persist.memo::<Trail>();
    loop {
        before(&trail);
        let idle = trail.idle.notified();
        tokio::pin!(idle);
        idle.as_mut().enable();
        if trail.is_idle() {
            return;
        }
        start(persist, Arc::clone(&trail));
        idle.await;
    }
}

pub async fn settled(persist: &PersistHandle) {
    until_idle(persist, |trail| trail.lock().queue_counts()).await;
}

pub async fn written_soon(persist: &PersistHandle) {
    if tokio::time::timeout(SOON, until_idle(persist, |_| {}))
        .await
        .is_err()
    {
        tracing::debug!("decisions: an earlier answer may not be stored yet");
    }
}

pub async fn settled_within(persist: &PersistHandle, limit: Duration) -> usize {
    match tokio::time::timeout(limit, settled(persist)).await {
        Ok(()) => 0,
        Err(_) => waiting(persist).max(1),
    }
}
