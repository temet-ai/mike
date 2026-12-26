use super::super::stop_commands::BackgroundCommand;
use super::db_tests::WaitingSeat;
use super::*;

fn own_test_runs() -> StopRequest {
    StopRequest {
        background_commands: vec![BackgroundCommand {
            id: "b1".to_owned(),
            command: "scripts/cx nextest run -p parser".to_owned(),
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
