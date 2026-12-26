use chrono::Duration;

use super::super::tests::Pushed;
use super::*;
use crate::launch::fleet::decisions::stop::waiting_seat::WaitingSeat;
use crate::launch::fleet::events::{
    EventPayload, NewFleetEvent, ReportFiled, SeatClosed, VerdictRecorded,
};
use crate::launch::fleet::seated::Seated;
use crate::store::persistence::fleet::tests::seed::{seed_request, seed_response, usage};
use crate::store::persistence::launch_repo::LaunchPersist as _;

const SERVER: &str = "npm run dev";

async fn mail_after(seat: &WaitingSeat, now: DateTime<Utc>) -> anyhow::Result<Vec<String>> {
    let seated = Seated::of_run(&seat.fx.handle, &seat.fx.run, &seat.def).await;
    let push = Pushed::default();
    let run = Run {
        push: &push,
        persist: &seat.fx.handle,
        def: &seat.def,
        seated: &seated,
        id: &seat.fx.run,
    };
    wake_late_seats(&run, now).await;
    push.to(seat.fx.worker)
}

async fn asks_again(
    seat: &WaitingSeat,
    agent: Option<&str>,
    (at, status): (DateTime<Utc>, &str),
) -> anyhow::Result<()> {
    let pool = seat.fx.handle.pool();
    let core = seat.fx.handle.launch().resolve_session_core(seat.fx.worker);
    let (session, project) = core.await?.ok_or_else(|| anyhow::anyhow!("no session"))?;
    let request = seed_request(pool, session, project, None, at).await?;
    if status == "complete" {
        seed_response(pool, request, &usage(1, 0, 0)).await?;
    }
    sqlx::query(
        "UPDATE requests.requests
            SET claude_code_agent_id = $2,
                status_id = (SELECT id FROM requests.statuses WHERE code = $3)
          WHERE id = $1",
    )
    .bind(request)
    .bind(agent)
    .bind(status)
    .execute(pool)
    .await?;
    Ok(())
}

async fn happens(seat: &WaitingSeat, payload: EventPayload) -> anyhow::Result<()> {
    seat.fx
        .handle
        .fleet()
        .append_fleet_event(&NewFleetEvent {
            run_id: seat.fx.run.clone(),
            task: Some("T1".into()),
            session_uuid: Some(seat.fx.worker),
            payload,
        })
        .await?;
    Ok(())
}

#[tokio::test]
async fn a_seat_that_stopped_behind_an_endless_command_is_woken_once_when_the_hour_is_over()
-> anyhow::Result<()> {
    let Some(seat) = WaitingSeat::boot().await? else {
        return Ok(());
    };
    seat.edit().await?;
    let launched_at = Utc::now() - Duration::minutes(30);
    seat.launches("b1", SERVER, (launched_at, None)).await?;

    let within = launched_at + Duration::minutes(59);
    assert!(mail_after(&seat, within).await?.is_empty());

    let over = launched_at + Duration::minutes(60);
    let mail = mail_after(&seat, over).await?;
    assert_eq!(mail.len(), 1, "{mail:?}");
    let line = "Your background command `npm run dev` has run for over an hour without an end, so your stops no longer wait for it. Still open: 1 changed file(s) are uncommitted and no check has passed since; run fleet_check, then fleet_commit.";
    assert!(mail[0].contains(line), "{mail:?}");

    let later = over + Duration::minutes(10);
    assert!(mail_after(&seat, later).await?.is_empty());
    seat.finish().await
}

#[tokio::test]
async fn a_seat_that_stopped_behind_an_endless_agent_is_not_stranded() -> anyhow::Result<()> {
    let Some(seat) = WaitingSeat::boot().await? else {
        return Ok(());
    };
    seat.edit().await?;
    let started = Utc::now() - Duration::minutes(30);
    seat.starts_agent("a1", None, started).await?;
    let after = |minutes| started + Duration::minutes(minutes);
    assert!(mail_after(&seat, after(59)).await?.is_empty());
    let mail = mail_after(&seat, after(60)).await?;
    assert_eq!(mail.len(), 1, "{mail:?}");
    let line = "Your agent `Review the parser` has run for over an hour without an end, so your stops no longer wait for it. Still open: 1 changed file(s)";
    assert!(mail[0].contains(line), "{mail:?}");
    assert!(mail_after(&seat, after(70)).await?.is_empty());
    seat.finish().await
}

#[tokio::test]
async fn a_seat_whose_command_ended_unheard_is_woken_with_what_is_open() -> anyhow::Result<()> {
    let Some(seat) = WaitingSeat::boot().await? else {
        return Ok(());
    };
    seat.edit().await?;
    let folder = tempfile::tempdir()?;
    let output = folder.path().join("b1.output");
    std::fs::write(&output, "ok\n[exited with code 0]\n")?;
    let ended = std::time::SystemTime::now() - std::time::Duration::from_secs(120);
    std::fs::File::options()
        .write(true)
        .open(&output)?
        .set_modified(ended)?;
    let launched_at = Utc::now() - Duration::minutes(20);
    let path = output.to_string_lossy();
    seat.launches("b1", SERVER, (launched_at, Some(&path)))
        .await?;

    let mail = mail_after(&seat, Utc::now()).await?;
    assert_eq!(mail.len(), 1, "{mail:?}");
    assert!(
        mail[0].contains("Your background command `npm run dev` has ended. Still open: 1 changed"),
        "{mail:?}"
    );
    seat.finish().await
}

#[tokio::test]
async fn only_the_seats_own_answered_request_counts_as_its_last_step() -> anyhow::Result<()> {
    let Some(seat) = WaitingSeat::boot().await? else {
        return Ok(());
    };
    seat.edit().await?;
    let launched_at = Utc::now() - Duration::minutes(70);
    seat.launches("b1", SERVER, (launched_at, None)).await?;
    let own = launched_at + Duration::minutes(1);
    asks_again(&seat, None, (own, "pending")).await?;
    let now = Utc::now();
    assert!(
        mail_after(&seat, now).await?.is_empty(),
        "a request without a response is still being answered"
    );
    sqlx::query("DELETE FROM requests.requests WHERE status_id = 1")
        .execute(seat.fx.handle.pool())
        .await?;
    asks_again(&seat, Some("a1"), (now, "complete")).await?;
    assert_eq!(mail_after(&seat, now).await?.len(), 1);
    seat.finish().await
}

#[tokio::test]
async fn a_seat_with_nothing_open_is_looked_at_again_only_after_the_pause() -> anyhow::Result<()> {
    let Some(seat) = WaitingSeat::boot().await? else {
        return Ok(());
    };
    seat.edit().await?;
    let check = seat.asks(seat.fx.worker, "scripts/check").await?;
    seat.ends(check, 0).await?;
    let launched_at = Utc::now() - Duration::minutes(70);
    seat.launches("b1", SERVER, (launched_at, None)).await?;
    let now = Utc::now();
    assert!(mail_after(&seat, now).await?.is_empty());
    seat.edit().await?;
    let paused = now + Duration::seconds(299);
    assert!(mail_after(&seat, paused).await?.is_empty());
    assert_eq!(mail_after(&seat, now + PAUSE).await?.len(), 1);
    seat.finish().await
}

#[tokio::test]
async fn a_closed_seat_is_not_woken() -> anyhow::Result<()> {
    let Some(seat) = WaitingSeat::boot().await? else {
        return Ok(());
    };
    seat.edit().await?;
    let launched_at = Utc::now() - Duration::minutes(70);
    seat.launches("b1", SERVER, (launched_at, None)).await?;
    let closed = EventPayload::SeatClosed(SeatClosed {
        reason: "task accepted".into(),
    });
    happens(&seat, closed).await?;
    assert!(mail_after(&seat, Utc::now()).await?.is_empty());
    seat.finish().await
}

#[tokio::test]
async fn a_command_started_after_the_report_wakes_the_seat_only_while_the_task_is_not_accepted()
-> anyhow::Result<()> {
    for accepted in [true, false] {
        let Some(mut seat) = WaitingSeat::boot().await? else {
            return Ok(());
        };
        if let Some(task) = seat.def.tasks.get_mut("T1") {
            task.criteria = vec!["C1".into()];
        }
        let note_uuid = Uuid::new_v4();
        happens(&seat, EventPayload::ReportFiled(ReportFiled { note_uuid })).await?;
        let verdict = EventPayload::VerdictRecorded(VerdictRecorded {
            note_uuid,
            criterion: "C1".into(),
            passed: accepted,
            needed: String::new(),
        });
        happens(&seat, verdict).await?;
        let launched_at = Utc::now() + Duration::minutes(1);
        seat.launches("b1", SERVER, (launched_at, None)).await?;
        let mail = mail_after(&seat, launched_at + Duration::hours(1)).await?;
        assert_eq!(mail.is_empty(), accepted, "{mail:?}");
        if let Some(mail) = mail.first() {
            assert!(
                mail.contains("task T1 has no report since you started it"),
                "{mail}"
            );
        }
        seat.finish().await?;
    }
    Ok(())
}
