use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::facts::{Observed, seat_facts};
use super::silence::{Look, ask_once, observe};
use super::supervise_tests::kinds;
use super::{Action, decide_seat};
use crate::launch::fleet::decisions::stop::waiting_seat::WaitingSeat;
use crate::launch::fleet::events::{EventPayload, NewFleetEvent, SeatLaunchRequested};
use crate::launch::fleet::seated::Seated;
use crate::launch::fleet::told;
use crate::launch::fleet::wake::tests::silent_mail;
use crate::store::persistence::conditions::NewCondition;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;

const MAIL_ARRIVED: &str =
    "UPDATE mailbox.messages SET channel_delivered_at = now() - interval '6 minutes'";
const MAIL_NEVER_ARRIVED: &str =
    "UPDATE mailbox.messages SET queued_at = now() - interval '6 minutes'";
const WAKE_ARRIVES: &str = "UPDATE mailbox.messages SET channel_delivered_at = now()
      WHERE starts_with(body, 'You have been silent')";
const LAST_REQUEST_FAILS: &str = "UPDATE responses.responses SET response_status = 529
      WHERE request_id = (SELECT id FROM requests.requests ORDER BY created_at DESC LIMIT 1)";
const LAST_REQUEST_IS_IN_A_TOOL: &str = "UPDATE responses.responses
        SET stop_reason_id = (SELECT id FROM responses.stop_reasons WHERE code = 'tool_use')
      WHERE request_id = (SELECT id FROM requests.requests ORDER BY created_at DESC LIMIT 1)";
const CALLS_ARE_ANSWERED: &str = "INSERT INTO tools.results
        (tool_use_id, request_id, ord, is_error, content, content_sha256, content_bytes, session_id)
      SELECT id, request_id, 0, false, '[]'::jsonb, 'sha', 2, session_id FROM tools.uses";
const TOOL_ENDS: &str = "UPDATE responses.responses SET stop_reason_id = NULL";

async fn quiet_seat() -> anyhow::Result<Option<WaitingSeat>> {
    let Some(seat) = WaitingSeat::boot().await? else {
        return Ok(None);
    };
    let requested = NewFleetEvent {
        run_id: seat.fx.run.clone(),
        task: Some("T1".into()),
        session_uuid: Some(seat.fx.worker),
        payload: EventPayload::SeatLaunchRequested(SeatLaunchRequested { launch_id: 1 }),
    };
    seat.fx
        .handle
        .fleet()
        .append_fleet_event(&requested)
        .await?;
    seat.steps(minutes_from_now(-10)).await?;
    Ok(Some(seat))
}

fn minutes_from_now(minutes: i64) -> DateTime<Utc> {
    Utc::now() + Duration::minutes(minutes)
}

async fn gets_mail(seat: &WaitingSeat, how: &'static str) -> anyhow::Result<()> {
    seat.fx
        .handle
        .launch()
        .insert_message(Uuid::new_v4(), seat.fx.worker, None, "the schema changed")
        .await?;
    happens(seat, how).await
}

async fn happens(seat: &WaitingSeat, update: &'static str) -> anyhow::Result<()> {
    sqlx::query(update).execute(seat.fx.handle.pool()).await?;
    Ok(())
}

async fn decided(seat: &WaitingSeat, now: DateTime<Utc>) -> anyhow::Result<Vec<Action>> {
    let (persist, run) = (&seat.fx.handle, seat.fx.run.as_str());
    let session = seat.fx.worker;
    let events = persist.fleet().fleet_events_since(run, 0).await?;
    let seated = Seated::of_run(persist, run, &seat.def).await;
    let told = told::load(persist, run).await;
    let look = Look {
        persist,
        run,
        seated: &seated,
        told: &told,
        now,
        watched_since: minutes_from_now(-60),
    };
    let (unread_mail, silence) = observe(&look, session, false).await;
    let id = persist
        .resolve_session_db_id(&session.to_string())
        .await?
        .ok_or_else(|| anyhow::anyhow!("the worker session is not stored"))?;
    let last_seen = persist.session_last_request_at(id).await?;
    let seen = Observed {
        last_seen,
        unread_mail,
        confirmed_by_request: last_seen.is_some(),
        silence,
        ..Observed::default()
    };
    let facts = seat_facts("T1", session, &events, &seen)
        .ok_or_else(|| anyhow::anyhow!("a requested launch gives facts"))?;
    Ok(decide_seat(&facts, now))
}

#[tokio::test]
async fn a_seat_that_ignores_a_wake_for_delivered_mail_is_replaced() -> anyhow::Result<()> {
    let Some(seat) = quiet_seat().await? else {
        return Ok(());
    };
    gets_mail(&seat, MAIL_ARRIVED).await?;
    assert!(decided(&seat, minutes_from_now(3)).await?.is_empty());
    assert_eq!(silent_mail(&seat, Utc::now()).await?.len(), 1);
    assert!(
        decided(&seat, minutes_from_now(3)).await?.is_empty(),
        "the wake has not arrived"
    );
    happens(&seat, WAKE_ARRIVES).await?;
    assert!(decided(&seat, minutes_from_now(1)).await?.is_empty());
    let steps = decided(&seat, minutes_from_now(3)).await?;
    assert_eq!(kinds(&steps), ["kill_seat", "replace"]);

    seat.steps(minutes_from_now(1)).await?;
    let later = decided(&seat, minutes_from_now(30)).await?;
    assert!(later.is_empty(), "it answered the wake: {later:?}");
    seat.finish().await
}

#[tokio::test]
async fn a_seat_whose_mail_never_arrived_is_woken_then_replaced_or_shown() -> anyhow::Result<()> {
    let Some(seat) = quiet_seat().await? else {
        return Ok(());
    };
    gets_mail(&seat, MAIL_NEVER_ARRIVED).await?;
    happens(&seat, "UPDATE mailbox.messages SET held_until_turn = true").await?;
    let held = silent_mail(&seat, Utc::now()).await?;
    assert!(held.is_empty(), "held mail wakes nobody: {held:?}");
    happens(&seat, "UPDATE mailbox.messages SET held_until_turn = false").await?;
    let woken = silent_mail(&seat, Utc::now()).await?;
    assert_eq!(woken.len(), 1, "{woken:?}");
    assert!(woken[0].contains("with 1 unread mike message(s)"));

    let unreachable = decided(&seat, minutes_from_now(6)).await?;
    assert_eq!(kinds(&unreachable), ["needs_you"]);
    happens(&seat, WAKE_ARRIVES).await?;
    let steps = decided(&seat, minutes_from_now(3)).await?;
    assert_eq!(kinds(&steps), ["kill_seat", "replace"]);
    seat.finish().await
}

#[tokio::test]
async fn a_seat_whose_turn_ended_in_an_api_error_is_woken_then_shown_once() -> anyhow::Result<()> {
    let Some(seat) = quiet_seat().await? else {
        return Ok(());
    };
    seat.steps(minutes_from_now(-9)).await?;
    happens(&seat, LAST_REQUEST_FAILS).await?;
    let woken = silent_mail(&seat, Utc::now()).await?;
    assert_eq!(woken.len(), 1, "{woken:?}");
    assert!(woken[0].contains("API error"), "{woken:?}");
    assert!(silent_mail(&seat, Utc::now()).await?.is_empty());
    assert!(decided(&seat, minutes_from_now(1)).await?.is_empty());

    seat.steps(minutes_from_now(1)).await?;
    happens(&seat, LAST_REQUEST_FAILS).await?;
    let steps = decided(&seat, minutes_from_now(7)).await?;
    let [Action::AskAboutSeat(ask)] = &steps[..] else {
        anyhow::bail!("the operator is not asked: {steps:?}");
    };
    let (persist, run) = (&seat.fx.handle, seat.fx.run.as_str());
    let fleet = persist
        .fleet()
        .find_fleet(run)
        .await?
        .ok_or_else(|| anyhow::anyhow!("the fleet is not stored"))?
        .fleet_uuid;
    ask_once(persist, (run, fleet), None, ask)
        .await
        .map_err(anyhow::Error::msg)?;
    let shown: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM workspace.session_notes
          WHERE status = 'operator' AND starts_with(title, 'NEEDS YOU: task T1')",
    )
    .fetch_one(persist.pool())
    .await?;
    assert_eq!(shown, 1);
    let again = decided(&seat, minutes_from_now(8)).await?;
    assert!(again.is_empty(), "it was already shown: {again:?}");
    seat.finish().await
}

#[tokio::test]
async fn a_woken_seat_in_a_tool_call_or_behind_a_wait_is_kept() -> anyhow::Result<()> {
    let Some(seat) = quiet_seat().await? else {
        return Ok(());
    };
    seat.launches("b1", "make all", (minutes_from_now(-9), None))
        .await?;
    happens(&seat, CALLS_ARE_ANSWERED).await?;
    gets_mail(&seat, MAIL_ARRIVED).await?;
    assert_eq!(silent_mail(&seat, Utc::now()).await?.len(), 1);
    happens(&seat, WAKE_ARRIVES).await?;
    let soon = || minutes_from_now(3);
    let steps = decided(&seat, soon()).await?;
    assert!(steps.is_empty(), "its command still runs: {steps:?}");
    happens(&seat, "UPDATE agents.work_items SET finished_at = now()").await?;
    assert_eq!(decided(&seat, soon()).await?.len(), 2);

    happens(&seat, LAST_REQUEST_IS_IN_A_TOOL).await?;
    let steps = decided(&seat, minutes_from_now(40)).await?;
    assert!(steps.is_empty(), "it is in a tool call: {steps:?}");
    happens(&seat, TOOL_ENDS).await?;

    seat.fx
        .handle
        .fleet()
        .insert_condition(&waits_an_hour(seat.fx.worker))
        .await?;
    let steps = decided(&seat, soon()).await?;
    assert!(steps.is_empty(), "it waits for a condition: {steps:?}");
    seat.finish().await
}

#[tokio::test]
async fn a_tool_call_hidden_behind_a_later_side_call_keeps_the_seat() -> anyhow::Result<()> {
    let Some(seat) = quiet_seat().await? else {
        return Ok(());
    };
    seat.launches("b1", "make all", (minutes_from_now(-9), None))
        .await?;
    happens(&seat, "DELETE FROM agents.work_items").await?;
    seat.steps(minutes_from_now(-8)).await?;
    gets_mail(&seat, MAIL_ARRIVED).await?;
    assert_eq!(silent_mail(&seat, Utc::now()).await?.len(), 1);
    happens(&seat, WAKE_ARRIVES).await?;

    for minutes in [3, 40] {
        let steps = decided(&seat, minutes_from_now(minutes)).await?;
        assert!(steps.is_empty(), "its call has no result yet: {steps:?}");
    }
    let dead = decided(&seat, minutes_from_now(120)).await?;
    assert_eq!(kinds(&dead), ["needs_you"], "never a kill");

    happens(&seat, CALLS_ARE_ANSWERED).await?;
    let steps = decided(&seat, minutes_from_now(3)).await?;
    assert_eq!(kinds(&steps), ["kill_seat", "replace"]);
    seat.finish().await
}

fn waits_an_hour(session: Uuid) -> NewCondition {
    NewCondition {
        machine_uuid: Uuid::new_v4(),
        created_by_session: Some(session),
        project_id: None,
        thread_slug: None,
        kind: "time".to_owned(),
        spec: serde_json::json!({}),
        not_before: minutes_from_now(60),
        deadline: None,
        check_every_secs: 300,
        action: "return".to_owned(),
        target_session: None,
        folder: None,
        brief: "go on".to_owned(),
    }
}
