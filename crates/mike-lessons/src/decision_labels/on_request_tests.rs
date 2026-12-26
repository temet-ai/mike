use std::cell::Cell;

use super::{FAILED_IN_A_ROW, Failures, RATE_PAUSES, SecondPass, Stopped, past_the_minutes_limit};
use crate::llm::LlmError;

fn failing(failed: usize) -> SecondPass {
    SecondPass {
        failed,
        last_failure: Some("timed out".to_owned()),
        ..SecondPass::default()
    }
}

#[test]
fn a_run_of_failures_stops_it_and_a_stored_answer_starts_the_count_again() {
    let mut failures = Failures::default();
    assert_eq!(failures.stop_after(failing(FAILED_IN_A_ROW - 1)), None);
    let one_stored = SecondPass {
        labelled: 1,
        ..failing(1)
    };
    assert_eq!(failures.stop_after(one_stored), None);
    assert_eq!(failures.stop_after(failing(FAILED_IN_A_ROW - 1)), None);
    assert_eq!(
        failures.stop_after(failing(1)),
        Some(Stopped::Failing("timed out".to_owned()))
    );
}

#[tokio::test(start_paused = true)]
async fn the_limit_of_a_minute_is_waited_out_and_a_usage_limit_is_not() -> anyhow::Result<()> {
    let asked = Cell::new(0);
    let after = |refusals: usize| {
        let asked = &asked;
        move || async move {
            asked.set(asked.get() + 1);
            if asked.get() > refusals {
                Ok(asked.get())
            } else {
                Err(LlmError::RateLimited { limit: 36 })
            }
        }
    };
    assert_eq!(past_the_minutes_limit(after(2)).await?, 3);
    asked.set(0);
    let gave_up = past_the_minutes_limit(after(usize::MAX)).await;
    assert!(matches!(gave_up, Err(LlmError::RateLimited { .. })));
    assert_eq!(asked.get(), RATE_PAUSES + 1);
    asked.set(0);
    let usage_limit = past_the_minutes_limit(|| async {
        asked.set(asked.get() + 1);
        Err::<(), _>(LlmError::UsageLimited {
            ran: true,
            wait_secs: 900,
            message: "weekly limit".to_owned(),
        })
    })
    .await;
    assert!(matches!(usage_limit, Err(LlmError::UsageLimited { .. })));
    assert_eq!(asked.get(), 1);
    Ok(())
}
