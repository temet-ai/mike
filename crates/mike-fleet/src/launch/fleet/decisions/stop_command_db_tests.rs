use chrono::Duration;

use super::super::stop_commands::{BackgroundCommand, waited_for};
use super::db_tests::WaitingSeat;
use super::*;

const TEST_RUN: &str = "scripts/cx nextest run -p parser";

fn own_test_runs() -> StopRequest {
    StopRequest {
        background_commands: vec![BackgroundCommand {
            id: "b1".to_owned(),
            command: TEST_RUN.to_owned(),
        }],
        ..StopRequest::default()
    }
}

#[tokio::test]
async fn stop_a_seat_whose_own_background_command_runs_is_sent_back_only_once_it_ended()
-> anyhow::Result<()> {
    let Some(seat) = WaitingSeat::boot().await? else {
        return Ok(());
    };
    seat.edit().await?;
    seat.launches("b1", TEST_RUN, (Utc::now(), None)).await?;
    for _ in 0..2 {
        let waiting = seat.stops_with(own_test_runs()).await?;
        assert_eq!(waiting.decision, Decision::LetThrough, "{waiting:?}");
        assert!(
            waiting.reason.contains("nextest run -p parser"),
            "{waiting:?}"
        );
    }
    assert!(!seat.jev_was_asked().await);

    let ended = seat.stops_with(StopRequest::default()).await?;
    assert_eq!(ended.decision, Decision::PushBack, "{ended:?}");
    seat.finish().await
}

#[tokio::test]
async fn stop_a_command_launched_over_an_hour_ago_is_not_waited_for_even_at_the_first_stop_mike_sees()
-> anyhow::Result<()> {
    let Some(seat) = WaitingSeat::boot().await? else {
        return Ok(());
    };
    seat.edit().await?;
    let launched_at = Utc::now() - Duration::minutes(61);
    seat.launches("b1", TEST_RUN, (launched_at, None)).await?;
    let stop = seat.stops_with(own_test_runs()).await?;
    assert_eq!(stop.decision, Decision::PushBack, "{stop:?}");
    seat.finish().await
}

#[tokio::test]
async fn stop_a_seat_whose_launches_cannot_be_read_is_not_sent_back() -> anyhow::Result<()> {
    let Some(seat) = WaitingSeat::boot().await? else {
        return Ok(());
    };
    let request = own_test_runs();
    seat.fx.handle.pool().close().await;
    let waited = waited_for(
        &seat.fx.handle,
        seat.fx.worker,
        &request.background_commands,
    )
    .await;
    assert_eq!(waited, request.background_commands.first());
    seat.finish().await
}
