use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::{PersistError, PersistHandle};

const FIRST_PROBE_DELAY: Duration = Duration::from_secs(1);
const MAX_PROBE_DELAY: Duration = Duration::from_secs(5);

const NO_ANSWER_CODES: [&str; 4] = ["53300", "57P01", "57P02", "57P03"];

#[derive(Default)]
struct CaptureReach {
    away: AtomicBool,
}

impl PersistHandle {
    pub async fn unless_away<T>(
        &self,
        call: impl Future<Output = Result<T, PersistError>>,
    ) -> Result<T, PersistError> {
        let reach = self.memo::<CaptureReach>();
        if reach.away.load(Ordering::Acquire) {
            return Err(known_away());
        }
        let answer = call.await;
        if let Err(error) = &answer
            && database_gave_no_answer(error)
            && !reach.away.swap(true, Ordering::AcqRel)
        {
            tracing::warn!(
                error = %error,
                "the capture database does not answer; requests are forwarded without waiting \
                 for it until it does"
            );
            crate::observability::spans::spawn_detached(self.clone().probe_until_back());
        }
        answer
    }

    async fn probe_until_back(self) {
        let mut delay = FIRST_PROBE_DELAY;
        while self.ping().await.is_err() && !self.pool.is_closed() {
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(MAX_PROBE_DELAY);
        }
        self.memo::<CaptureReach>()
            .away
            .store(false, Ordering::Release);
        tracing::info!("the capture database answers again");
    }
}

fn known_away() -> PersistError {
    PersistError::Database(sqlx::Error::Io(std::io::Error::new(
        std::io::ErrorKind::NotConnected,
        "the database did not answer a moment ago and is asked again in the background",
    )))
}

fn database_gave_no_answer(error: &PersistError) -> bool {
    match error {
        PersistError::Connect { .. } => true,
        PersistError::Database(sqlx::Error::PoolTimedOut | sqlx::Error::Io(_)) => true,
        PersistError::Database(sqlx::Error::Database(refusal)) => refusal
            .code()
            .is_some_and(|code| code.starts_with("08") || NO_ANSWER_CODES.contains(&code.as_ref())),
        _ => false,
    }
}
