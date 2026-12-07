use std::time::{Duration, Instant};

use chrono::Utc;

use super::*;
use crate::llm::limiter::LimiterLimits;

fn limiter(name: &'static str) -> Arc<CallLimiter> {
    saved(
        CallLimiter::with_limits(LimiterLimits::fixed(
            100,
            Duration::from_secs(60),
            1_000,
            Duration::from_secs(3_600),
        )),
        name,
    )
}

fn row(used: i32, started_ago: chrono::Duration) -> WindowRow {
    WindowRow {
        used,
        window_start: Utc::now() - started_ago,
    }
}

fn window_key(limiter: &str, window: &str, role: LlmRole) -> WindowKey {
    (
        limiter.to_owned(),
        window.to_owned(),
        role.label().to_owned(),
    )
}

#[test]
fn restore_puts_back_used_calls_of_windows_still_open() {
    let limiter = limiter("persist_test_a");
    let role = LlmRole::Steerer;
    restore(vec![
        (
            window_key("persist_test_a", RATE, role),
            row(3, chrono::Duration::seconds(10)),
        ),
        (
            window_key("persist_test_a", CEILING, role),
            row(7, chrono::Duration::minutes(90)),
        ),
    ]);
    let snapshot = limiter.snapshot();
    assert_eq!(snapshot.calls_this_minute, 3);
    assert_eq!(snapshot.calls_in_ceiling_window, 0);
}

#[test]
fn admit_writes_used_for_its_role_under_one_window_start() -> anyhow::Result<()> {
    let limiter = limiter("persist_test_b");
    let role = LlmRole::Eval;
    limiter.admit(role, None)?;
    limiter.admit(role, None)?;
    let saved = WINDOWS.get(&window_key("persist_test_b", RATE, role));
    let Read::Known(Some(rate)) = saved else {
        anyhow::bail!("no rate row after two admits: {saved:?}");
    };
    assert_eq!(rate.used, 2);
    let loaded = load(
        "persist_test_b",
        RATE,
        Duration::from_secs(60),
        Instant::now(),
    )
    .ok_or_else(|| anyhow::anyhow!("the saved window must load"))?;
    assert_eq!(loaded.used[role.index()], 2);
    Ok(())
}
