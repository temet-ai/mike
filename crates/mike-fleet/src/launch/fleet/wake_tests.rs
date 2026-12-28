use std::sync::Mutex;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::{Reason, Run, SEAT_WOKEN, reasons, silent, wake_silent_seats};
use crate::base_state::{MailPush, PushFuture};
use crate::launch::fleet::decisions::stop::waiting_seat::WaitingSeat;
use crate::launch::fleet::seated::Seated;
use crate::store::models::SystemReminder;
use crate::store::persistence::fleet::{LastStep, UnreadMail};
use crate::store::persistence::launch_repo::LaunchPersist as _;

#[derive(Default)]
pub struct Pushed(Mutex<Vec<(Uuid, String)>>);

impl Pushed {
    pub fn to(&self, seat: Uuid) -> anyhow::Result<Vec<String>> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|held| held.into_inner()))
            .into_iter()
            .map(|(to, body)| {
                anyhow::ensure!(to == seat, "{to} was mailed");
                Ok(body)
            })
            .collect()
    }
}

impl MailPush for Pushed {
    fn push_via_remote_control<'a>(&'a self, _: Uuid, _: &'a SystemReminder) -> PushFuture<'a> {
        Box::pin(async { false })
    }

    fn deliver_or_enqueue(&self, to: Uuid, reminder: SystemReminder) -> PushFuture<'_> {
        let mut pushed = self.0.lock().unwrap_or_else(|held| held.into_inner());
        pushed.push((to, reminder.payload));
        Box::pin(async { true })
    }

    fn push_or_queue(&self, _: Uuid, _: SystemReminder) -> PushFuture<'_> {
        Box::pin(async { false })
    }
}

pub async fn silent_mail(seat: &WaitingSeat, now: DateTime<Utc>) -> anyhow::Result<Vec<String>> {
    let seated = Seated::of_run(&seat.fx.handle, &seat.fx.run, &seat.def).await;
    let push = Pushed::default();
    let run = Run {
        push: &push,
        persist: &seat.fx.handle,
        def: &seat.def,
        seated: &seated,
        id: &seat.fx.run,
    };
    wake_silent_seats(&run, now).await;
    push.to(seat.fx.worker)
}

async fn all_mail_is_delivered(seat: &WaitingSeat) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE mailbox.messages SET sent_at = now() - interval '6 minutes' WHERE sent_at IS NULL",
    )
    .execute(seat.fx.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn a_silent_seat_with_unread_mail_is_woken_once_for_it() -> anyhow::Result<()> {
    let Some(seat) = WaitingSeat::boot().await? else {
        return Ok(());
    };
    let last = Utc::now() - Duration::minutes(10);
    seat.launches("b1", "true", (last, None)).await?;
    let message = Uuid::new_v4();
    let stored = seat.fx.handle.launch();
    stored
        .insert_message(message, seat.fx.worker, None, "the schema changed")
        .await?;
    assert!(silent_mail(&seat, Utc::now()).await?.is_empty());
    all_mail_is_delivered(&seat).await?;

    assert!(
        silent_mail(&seat, last + Duration::seconds(299))
            .await?
            .is_empty()
    );
    let woken = silent_mail(&seat, Utc::now()).await?;
    assert_eq!(woken.len(), 1, "{woken:?}");
    assert!(woken[0].contains("with 1 unread mike message(s)"));
    let written: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mailbox.messages WHERE starts_with(body, 'You have been silent')",
    )
    .fetch_one(seat.fx.handle.pool())
    .await?;
    assert_eq!(written, 1, "the wake is a mail that exists");
    let recorded: i64 =
        sqlx::query_scalar("SELECT count(*) FROM workspace.change_events WHERE subject = $1")
            .bind(SEAT_WOKEN)
            .fetch_one(seat.fx.handle.pool())
            .await?;
    assert_eq!(recorded, 1);

    all_mail_is_delivered(&seat).await?;
    seat.launches("b2", "true", (Utc::now(), None)).await?;
    let later = Utc::now() + Duration::minutes(10);
    assert!(
        silent_mail(&seat, later).await?.is_empty(),
        "neither the same mail nor the wake itself wakes the seat again"
    );
    seat.finish().await
}

#[tokio::test]
async fn a_silent_seat_is_woken_for_channel_mail_it_never_took_a_turn_on() -> anyhow::Result<()> {
    let Some(seat) = WaitingSeat::boot().await? else {
        return Ok(());
    };
    let last = Utc::now() - Duration::minutes(10);
    seat.launches("b1", "true", (last, None)).await?;
    channel_mail(&seat, "the schema changed").await?;
    mark(
        &seat,
        "UPDATE mailbox.messages SET channel_delivered_at = now()",
    )
    .await?;
    let woken = silent_mail(&seat, Utc::now()).await?;
    assert!(woken.is_empty(), "the mail has only just come: {woken:?}");

    mark(
        &seat,
        "UPDATE mailbox.messages SET channel_delivered_at = now() - interval '6 minutes', consumed_at = now()",
    )
    .await?;
    assert!(silent_mail(&seat, Utc::now()).await?.is_empty(), "read");
    mark(&seat, "UPDATE mailbox.messages SET consumed_at = NULL").await?;
    assert_eq!(silent_mail(&seat, Utc::now()).await?.len(), 1);

    channel_mail(&seat, "and the parser too").await?;
    mark(
        &seat,
        "UPDATE mailbox.messages SET channel_delivered_at = now() - interval '6 minutes'",
    )
    .await?;
    let soon = silent_mail(&seat, Utc::now() + Duration::minutes(14)).await?;
    assert!(soon.is_empty(), "just woken: {soon:?}");
    let quarter = Utc::now() + Duration::minutes(16);
    assert_eq!(silent_mail(&seat, quarter).await?.len(), 1, "still silent");
    let same = silent_mail(&seat, Utc::now() + Duration::minutes(40)).await?;
    assert!(same.is_empty(), "no newer mail: {same:?}");

    channel_mail(&seat, "and the docs").await?;
    mark(
        &seat,
        "UPDATE mailbox.messages SET channel_delivered_at = now() - interval '6 minutes'",
    )
    .await?;
    let spoke = Utc::now() + Duration::seconds(5);
    seat.launches("b2", "true", (spoke, None)).await?;
    let later = spoke + Duration::minutes(6);
    assert_eq!(silent_mail(&seat, later).await?.len(), 1, "a new silence");
    seat.finish().await
}

async fn channel_mail(seat: &WaitingSeat, text: &str) -> anyhow::Result<()> {
    seat.fx
        .handle
        .launch()
        .insert_message(Uuid::new_v4(), seat.fx.worker, None, text)
        .await?;
    Ok(())
}

async fn mark(seat: &WaitingSeat, update: &'static str) -> anyhow::Result<()> {
    sqlx::query(update).execute(seat.fx.handle.pool()).await?;
    Ok(())
}

#[tokio::test]
async fn mail_that_an_answered_request_carried_wakes_nobody() -> anyhow::Result<()> {
    let Some(seat) = WaitingSeat::boot().await? else {
        return Ok(());
    };
    let last = Utc::now() - Duration::minutes(10);
    seat.launches("b1", "true", (last, None)).await?;
    seat.fx
        .handle
        .launch()
        .insert_message(Uuid::new_v4(), seat.fx.worker, None, "read already")
        .await?;
    sqlx::query(
        "UPDATE mailbox.messages
            SET sent_at = now() - interval '6 minutes', sent_request_id = (SELECT max(id) FROM requests.requests)",
    )
    .execute(seat.fx.handle.pool())
    .await?;
    assert!(silent_mail(&seat, Utc::now()).await?.is_empty());
    seat.finish().await
}

fn step(at: DateTime<Utc>) -> LastStep {
    LastStep {
        at,
        is_working: false,
        has_failed: false,
        ended_at: at,
        answered_at: Some(at),
        open_call_at: None,
    }
}

#[test]
fn a_seat_silent_five_minutes_with_unread_mail_gets_one_wake() {
    let last = Utc::now();
    let mail = UnreadMail {
        count: 1,
        newest: 7,
        last_wake: None,
        wake_delivered_at: None,
    };
    let due = |unread, step, after| reasons(unread, Some(step), last + Duration::seconds(after));
    assert!(due(Some(mail), step(last), 299).is_empty());
    assert_eq!(due(Some(mail), step(last), 300), [Reason::Unread(mail)]);
    assert!(due(None, step(last), 900).is_empty());
    let woken = UnreadMail {
        last_wake: Some(last + Duration::seconds(300)),
        ..mail
    };
    assert!(due(Some(woken), step(last), 320).is_empty());
    let in_a_tool = LastStep {
        is_working: true,
        ..step(last)
    };
    assert!(due(Some(mail), in_a_tool, 2400).is_empty());
}

#[test]
fn a_seat_whose_last_request_failed_is_woken_without_unread_mail() {
    let last = Utc::now();
    let failed = LastStep {
        has_failed: true,
        answered_at: Some(last - Duration::minutes(1)),
        ..step(last)
    };
    let due = |after| reasons(None, Some(failed), last + Duration::seconds(after));
    assert!(due(299).is_empty());
    assert_eq!(due(300), [Reason::ApiError(failed)]);
}

#[test]
fn a_seat_with_no_request_is_silent() {
    assert!(silent(None, Utc::now()));
}

#[test]
fn a_seat_that_spoke_under_five_minutes_ago_is_not_woken() {
    let now = Utc::now();
    assert!(!silent(Some(now - Duration::seconds(299)), now));
}

#[test]
fn a_seat_silent_for_five_minutes_is_woken() {
    let now = Utc::now();
    assert!(silent(Some(now - Duration::seconds(300)), now));
}
