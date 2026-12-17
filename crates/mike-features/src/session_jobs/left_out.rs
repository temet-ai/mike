use super::Actor;
use crate::store::persistence::eval_repo::EvalPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};
use std::time::Duration;
use tokio::time::Instant;

const PASS_EVERY: Duration = Duration::from_secs(600);
const BATCH: u32 = 500;
const BATCHES_PER_PASS: u32 = 20;

#[derive(Default)]
pub(super) struct LeftOut {
    last_pass: Option<Instant>,
}

impl LeftOut {
    pub(super) async fn run_if_due(&mut self, db: &PersistHandle, actor: Actor) {
        if !matches!(actor, Actor::Turn | Actor::Session) || !self.is_due() {
            return;
        }
        let settled = settle(db, actor, BATCH).await;
        let settled = crate::logged::ok_or_warn(settled, "session_jobs.settle_left_out");
        if let Some(rows @ 1..) = settled {
            tracing::info!(
                actor = actor.name(),
                rows,
                "settled work its claim leaves out"
            );
        }
    }

    fn is_due(&mut self) -> bool {
        let due = self.last_pass.is_none_or(|at| at.elapsed() >= PASS_EVERY);
        if due {
            self.last_pass = Some(Instant::now());
        }
        due
    }
}

pub(super) async fn settle(
    db: &PersistHandle,
    actor: Actor,
    batch: u32,
) -> Result<u64, PersistError> {
    let mut settled = 0;
    for _ in 0..BATCHES_PER_PASS {
        let rows = db.eval().settle_left_out(actor.name(), batch).await?;
        settled += rows;
        if rows < u64::from(batch) {
            break;
        }
    }
    Ok(settled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_pass_is_due_at_the_start_and_every_ten_minutes() {
        let mut left_out = LeftOut::default();
        assert!(left_out.is_due());
        tokio::time::advance(PASS_EVERY - Duration::from_secs(1)).await;
        assert!(!left_out.is_due());
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(left_out.is_due());
        assert!(!left_out.is_due());
    }
}
