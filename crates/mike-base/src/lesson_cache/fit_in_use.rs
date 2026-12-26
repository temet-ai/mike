use std::sync::Arc;
use std::time::Instant;

use arc_swap::ArcSwapOption;

use super::lent::HOLDS_FOR;
use super::selection_model::ActiveSelection;

#[derive(Debug)]
struct Confirmed {
    fit: Arc<ActiveSelection>,
    at: Instant,
}

#[derive(Debug, Default)]
pub(super) struct FitInUse(ArcSwapOption<Confirmed>);

impl FitInUse {
    pub fn confirm(&self, fit: Option<ActiveSelection>, at: Instant) {
        let confirmed = fit.map(|fit| Confirmed {
            fit: Arc::new(fit),
            at,
        });
        self.0.store(confirmed.map(Arc::new));
    }

    pub fn at(&self, now: Instant) -> Option<Arc<ActiveSelection>> {
        let confirmed = self.0.load();
        let confirmed = confirmed.as_ref()?;
        let holds = now.saturating_duration_since(confirmed.at) < HOLDS_FOR;
        holds.then(|| Arc::clone(&confirmed.fit))
    }
}

#[cfg(test)]
#[path = "fit_in_use_tests.rs"]
mod tests;
