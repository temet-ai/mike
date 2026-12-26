use std::collections::HashSet;
use std::hint::black_box;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Instant;

use super::relevance::{Considered, LeftAt};
use super::selection_model::{ActiveSelection, SelectionCall};

tokio::task_local! {
    static OF_THIS_PROMPT: Arc<FitCost>;
}

#[derive(Debug, Default)]
pub struct FitCost {
    fit: AtomicI64,
    nanos: AtomicU64,
    chosen: AtomicU64,
    left_to_ask: AtomicU64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tried {
    pub fit: i64,
    pub micros: i64,
    pub settles: bool,
}

impl FitCost {
    pub fn read(&self) -> Option<Tried> {
        let fit = self.fit.load(Ordering::Relaxed);
        let micros = self.nanos.load(Ordering::Relaxed).div_ceil(1_000);
        (fit > 0).then(|| Tried {
            fit,
            micros: i64::try_from(micros).unwrap_or(i64::MAX),
            settles: self.chosen.load(Ordering::Relaxed) > 0
                && self.left_to_ask.load(Ordering::Relaxed) == 0,
        })
    }
}

pub async fn counted<F: Future>(cost: Arc<FitCost>, call: F) -> F::Output {
    OF_THIS_PROMPT.scope(cost, call).await
}

fn settled(fit: &ActiveSelection, one: &Considered<'_>) -> bool {
    let inputs = one.placed.choice.inputs;
    inputs.is_some_and(|inputs| black_box(fit.estimate(&inputs)).call != SelectionCall::Ask)
}

pub(super) fn time(
    fit: &ActiveSelection,
    considered: &[Considered<'_>],
    only_as_topics: Option<&HashSet<i64>>,
) {
    let timed = OF_THIS_PROMPT.try_with(|cost| {
        let started = Instant::now();
        let settled: Vec<bool> = considered.iter().map(|one| settled(fit, one)).collect();
        let nanos = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
        let is_topic = |id: &i64| only_as_topics.is_some_and(|topics| topics.contains(id));
        let chosen = considered
            .iter()
            .zip(settled)
            .filter(|(one, _)| one.left_at == LeftAt::Chosen && !is_topic(&one.placed.lesson.id));
        for (_, settled) in chosen {
            cost.chosen.fetch_add(1, Ordering::Relaxed);
            cost.left_to_ask
                .fetch_add(u64::from(!settled), Ordering::Relaxed);
        }
        cost.fit.store(fit.fit_id, Ordering::Relaxed);
        cost.nanos.fetch_add(nanos, Ordering::Relaxed);
    });
    timed.unwrap_or_default();
}
