use chrono::Duration;

use super::super::stop_commands::{BackgroundAgent, BackgroundCommand, waited_for};
use super::waiting_seat::WaitingSeat;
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

fn own_reviewer_runs() -> StopRequest {
    StopRequest {
        background_agents: vec![BackgroundAgent {
            id: "a1".to_owned(),
            description: "Review the parser".to_owned(),
        }],
        ..StopRequest::default()
    }
}

#[tokio::test]
async fn stop_a_seat_whose_own_agent_runs_is_sent_back_only_once_it_ended() -> anyhow::Result<()> {
    let Some(mut seat) = WaitingSeat::boot().await? else {
        return Ok(());
    };
    seat.owes_a_report();
    seat.edit().await?;
    seat.starts_agent("a1", None, Utc::now()).await?;
    let waiting = seat.stops_with(own_reviewer_runs()).await?;
    assert_eq!(waiting.decision, Decision::LetThrough, "{waiting:?}");
    assert!(waiting.reason.contains("Review the parser"), "{waiting:?}");
    assert!(!seat.jev_was_asked().await);
    let pool = seat.fx.handle.pool();
    crate::llm::decisions::trace::settled(&seat.fx.handle).await;
    let rule: Option<String> = sqlx::query_scalar(
        "SELECT reason FROM decisions.opportunities
          WHERE point = 'fleet_stop_check' AND eligibility = 'settled_by_rule'",
    )
    .fetch_one(pool)
    .await?;
    assert_eq!(rule.as_deref(), Some("own_agent_running"));

    seat.steps(Utc::now()).await?;
    let ended = seat.stops_with(StopRequest::default()).await?;
    assert_eq!(ended.decision, Decision::PushBack, "{ended:?}");
    every_stop_by_rule_is_confirmed(&seat).await?;
    seat.finish().await
}

async fn every_stop_by_rule_is_confirmed(seat: &WaitingSeat) -> anyhow::Result<()> {
    let handle = &seat.fx.handle;
    let (_, sent_back) = seat.steps(Utc::now()).await?;
    sqlx::query("UPDATE requests.requests SET human_prompt = $2 WHERE id = $1")
        .bind(sent_back)
        .bind("Stop hook feedback: run fleet_check")
        .execute(handle.pool())
        .await?;
    crate::llm::decisions::trace::settled(handle).await;
    crate::launch::fleet::learned::sync(handle).await?;
    let stops: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT o.reason, e.consumer, e.action || ' ' || e.status, count(*)
           FROM decisions.effects e
           JOIN decisions.opportunities o ON o.id = e.opportunity_id
          WHERE o.point = 'fleet_stop_check' AND starts_with(e.destination, 'stop:')
          GROUP BY 1, 2, 3 ORDER BY 1",
    )
    .fetch_all(handle.pool())
    .await?;
    let by = |rule: &str, came_to: &str| {
        let consumer = "stop_hook".to_owned();
        (rule.to_owned(), consumer, came_to.to_owned(), 2)
    };
    assert_eq!(
        stops,
        [
            by("own_agent_running", "let_through delivered"),
            by("unchecked_changes", "pushed_back delivered"),
        ]
    );
    Ok(())
}

#[tokio::test]
async fn stop_an_agent_that_blocks_nothing_holds_no_seat_until_the_seat_asks_it_again()
-> anyhow::Result<()> {
    let Some(mut seat) = WaitingSeat::boot().await? else {
        return Ok(());
    };
    seat.edit().await?;
    seat.starts_agent("a1", None, Utc::now()).await?;
    let owes_nothing = seat.stops_with(own_reviewer_runs()).await?;
    assert_eq!(
        owes_nothing.decision,
        Decision::PushBack,
        "{owes_nothing:?}"
    );

    seat.owes_a_report();
    sqlx::query("UPDATE agents.work_items SET owner_agent_id = 'a0'")
        .execute(seat.fx.handle.pool())
        .await?;
    let of_a_helper = seat.stops_with(own_reviewer_runs()).await?;
    assert_eq!(of_a_helper.decision, Decision::PushBack, "{of_a_helper:?}");

    sqlx::query(
        "UPDATE agents.work_items
            SET owner_agent_id = NULL, launched_at = now() - interval '61 minutes'",
    )
    .execute(seat.fx.handle.pool())
    .await?;
    let past_its_hour = seat.stops_with(own_reviewer_runs()).await?;
    assert_eq!(
        past_its_hour.decision,
        Decision::PushBack,
        "{past_its_hour:?}"
    );

    seat.asks_agent_again("a1", Utc::now()).await?;
    let asked_again = seat.stops_with(own_reviewer_runs()).await?;
    assert_eq!(
        asked_again.decision,
        Decision::LetThrough,
        "{asked_again:?}"
    );
    seat.finish().await
}
