use std::time::{Duration, Instant};

use super::step_clock_between_children;

#[tokio::test]
async fn stepped_clock_passes_a_long_sleep_without_waiting_for_it() {
    let started = Instant::now();
    let virtual_start = tokio::time::Instant::now();
    step_clock_between_children(
        Duration::from_secs(60),
        tokio::time::sleep(Duration::from_secs(600)),
    )
    .await;
    assert!(virtual_start.elapsed() >= Duration::from_secs(600));
    assert!(started.elapsed() < Duration::from_secs(60));
}

#[tokio::test]
async fn stepped_clock_stands_still_while_a_child_runs() -> anyhow::Result<()> {
    let output = step_clock_between_children(
        Duration::from_secs(1),
        tokio::time::timeout(
            Duration::from_secs(1),
            tokio::process::Command::new("sleep").arg("0.05").output(),
        ),
    )
    .await??;
    assert!(output.status.success());
    Ok(())
}
