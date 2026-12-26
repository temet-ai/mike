use std::sync::Mutex;

use chrono::Duration;

use super::*;
use crate::base_state::PushFuture;
use crate::launch::fleet::decisions::stop::db_tests::WaitingSeat;
use crate::store::models::SystemReminder;

const SERVER: &str = "npm run dev";

#[derive(Default)]
struct Pushed(Mutex<Vec<(Uuid, String)>>);

impl Pushed {
    fn take(&self) -> Vec<(Uuid, String)> {
        std::mem::take(&mut self.0.lock().unwrap_or_else(|held| held.into_inner()))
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

async fn mail_after(seat: &WaitingSeat, now: DateTime<Utc>) -> anyhow::Result<Vec<String>> {
    let pushed = Pushed::default();
    let fleet = (&seat.def, seat.fx.run.as_str());
    wake_late_seats(&pushed, &seat.fx.handle, fleet, now).await;
    pushed
        .take()
        .into_iter()
        .map(|(to, body)| {
            anyhow::ensure!(to == seat.fx.worker, "{to} was mailed");
            Ok(body)
        })
        .collect()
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
