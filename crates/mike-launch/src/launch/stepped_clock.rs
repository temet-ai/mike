use std::convert::Infallible;
use std::future::Future;
use std::time::Duration;

use crate::launch::process;

const CHILD_POLL: Duration = Duration::from_millis(1);

pub(super) async fn step_clock_between_children<F: Future>(step: Duration, work: F) -> F::Output {
    tokio::time::pause();
    let output = tokio::select! {
        output = work => output,
        never = step_while_no_child_runs(step) => match never {},
    };
    tokio::time::resume();
    output
}

async fn step_while_no_child_runs(step: Duration) -> Infallible {
    loop {
        let _ = tokio::task::spawn_blocking(|| std::thread::sleep(CHILD_POLL)).await;
        if process::children(std::process::id()).is_empty() {
            tokio::time::advance(step).await;
        }
    }
}

#[cfg(test)]
#[path = "stepped_clock_tests.rs"]
mod tests;
