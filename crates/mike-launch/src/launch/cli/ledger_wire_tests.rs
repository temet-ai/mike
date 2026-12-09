use super::ClosedBody;
use crate::session_state::EndReason;

#[test]
fn closed_body_without_ended_reads_launch_closed() -> anyhow::Result<()> {
    let body: ClosedBody =
        serde_json::from_str(r#"{"reason":"seat retired","process_exited":true}"#)?;
    assert_eq!(body.end_reason(), EndReason::LaunchClosed);
    Ok(())
}

#[test]
fn closed_body_with_killed_round_trips_killed() -> anyhow::Result<()> {
    let body = ClosedBody {
        reason: "kill --session".into(),
        process_exited: Some(true),
        ended: Some(EndReason::Killed),
    };
    let wire = serde_json::to_string(&body)?;
    assert!(wire.contains(r#""ended":"killed""#), "{wire}");
    let back: ClosedBody = serde_json::from_str(&wire)?;
    assert_eq!(back.end_reason(), EndReason::Killed);
    Ok(())
}
