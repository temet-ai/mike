use std::future::Future;
use std::pin::Pin;

use super::{Link, LlmError, Settled, SideCallChain, most_telling};

pub(super) async fn race<T, L, N>(local: &Link, mut attempt: Pin<&mut L>, next: N) -> Settled<T>
where
    L: Future<Output = Settled<T>>,
    N: Future<Output = Settled<T>>,
{
    let mut next = std::pin::pin!(next);
    let (local_error, next_error) = tokio::select! {
        settled = &mut attempt => match settled {
            Ok(outcome) => return Ok(outcome),
            Err(local_error) => match next.await {
                Ok(outcome) => return Ok(outcome),
                Err(next_error) => (local_error, next_error),
            },
        },
        answered = &mut next => match answered {
            Ok(outcome) => {
                SideCallChain::note_failure(local, &LlmError::Timeout);
                return Ok(outcome);
            }
            Err(next_error) => match attempt.await {
                Ok(outcome) => return Ok(outcome),
                Err(local_error) => (local_error, next_error),
            },
        },
    };
    Err(most_telling(Some(local_error), next_error))
}

#[cfg(test)]
#[path = "race_tests.rs"]
mod tests;
