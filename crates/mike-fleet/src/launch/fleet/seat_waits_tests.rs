use chrono::{Duration, SubsecRound, Utc};
use serde_json::json;
use uuid::Uuid;

use super::{Seats, seats_that_wait, waits_for};
use crate::launch::fleet::decisions::test_support::DecisionsFixture;
use crate::store::persistence::conditions::NewCondition;
use crate::store::persistence::fleet_repo::FleetPersist as _;

fn condition(by: Uuid, kind: &str, spec: serde_json::Value) -> NewCondition {
    NewCondition {
        machine_uuid: Uuid::new_v4(),
        created_by_session: Some(by),
        project_id: None,
        thread_slug: None,
        kind: kind.to_owned(),
        spec,
        not_before: Utc::now(),
        deadline: Some(Utc::now().trunc_subsecs(3) + Duration::hours(1)),
        check_every_secs: 300,
        action: "return".to_owned(),
        target_session: None,
        folder: None,
        brief: "go on".to_owned(),
    }
}

#[test]
fn a_wait_says_in_words_what_it_is_for() {
    let peer = Uuid::from_u128(7);
    let seats = Seats::from([(peer, "rust-T2".to_owned())]);
    let stranger = Uuid::from_u128(0xabcd_ef01 << 96);
    for (kind, spec, expected) in [
        ("time", json!({}), "a set time"),
        (
            "session_turn_ended",
            json!({"session_uuid": peer}),
            "the end of a turn of rust-T2",
        ),
        (
            "session_ended",
            json!({"session_uuid": stranger}),
            "the end of session abcdef01",
        ),
        (
            "fleet_event",
            json!({"run_id": "r", "kind": "check_finished", "task": "T1"}),
            "the fleet event check_finished of task T1",
        ),
        (
            "words",
            json!({"session_uuid": peer, "text": "the parser\n  builds"}),
            "rust-T2: the parser builds",
        ),
    ] {
        assert_eq!(waits_for(kind, &spec, &seats), expected);
    }
    let long = json!({"query": "select 1 ".repeat(60)});
    let cut = waits_for("sql", &long, &seats);
    assert!(cut.ends_with('…') && cut.chars().count() <= 201, "{cut}");
}

#[tokio::test]
async fn a_seat_that_waits_is_shown_with_its_deadline_and_one_that_does_not_is_left_out()
-> anyhow::Result<()> {
    let Some(fx) = DecisionsFixture::boot(json!({})).await? else {
        return Ok(());
    };
    sqlx::query("UPDATE launch.launches SET opened = true, opened_at = now()")
        .execute(fx.handle.pool())
        .await?;
    let fleet = fx.handle.fleet();
    let time = condition(fx.worker, "time", json!({}));
    let first = fleet.insert_condition(&time).await?;
    let text = json!({"session_uuid": fx.peer, "text": "the docs are done"});
    let words = condition(fx.worker, "words", text);
    let second = fleet.insert_condition(&words).await?;
    let reason = "it still writes the second page";
    fleet
        .mark_condition_judged(second.id, Utc::now(), ("not_yet", reason))
        .await?;

    let waiting = seats_that_wait(&fx.handle, Some(&fx.run)).await;
    let [seat] = waiting.as_slice() else {
        anyhow::bail!("one waiting seat expected: {waiting:?}");
    };
    assert_eq!((seat.seat.as_str(), seat.session), ("worker-T1", fx.worker));
    let shown: Vec<_> = seat
        .waits
        .iter()
        .map(|w| (w.condition, w.deadline))
        .collect();
    assert_eq!(
        shown,
        [
            (first.condition_uuid, time.deadline),
            (second.condition_uuid, words.deadline)
        ]
    );
    let told = seat.waits[1].last_verdict.as_ref();
    let told = told.map(|last| (last.answer.as_str(), last.reason.as_str()));
    assert_eq!(told, Some(("not_yet", reason)));
    assert_eq!(seat.waits[1].waits_for, "worker-T2: the docs are done");

    let pool = fx.handle.pool();
    sqlx::query("UPDATE launch.launches SET closed_at = now()")
        .execute(pool)
        .await?;
    let closed = seats_that_wait(&fx.handle, Some(&fx.run)).await;
    assert!(
        closed.is_empty(),
        "a closed seat waits for nothing: {closed:?}"
    );
    relaunch_in_the_same_session(pool, fx.worker).await?;
    let relaunched = seats_that_wait(&fx.handle, Some(&fx.run)).await;
    let waits: Vec<_> = relaunched.iter().map(|seat| seat.waits.len()).collect();
    assert_eq!(waits, [2], "the seat runs again: {relaunched:?}");

    sqlx::query("UPDATE launch.conditions SET state = 'fired', fired_at = now()")
        .execute(fx.handle.pool())
        .await?;
    let ended = seats_that_wait(&fx.handle, Some(&fx.run)).await;
    let ended: Vec<_> = ended.iter().flat_map(|seat| &seat.waits).collect();
    assert_eq!(ended.len(), 1, "the last judged one stays to look up");
    assert!(!ended[0].is_open() && ended[0].last_verdict.is_some());
    fx.finish().await
}

async fn relaunch_in_the_same_session(pool: &sqlx::PgPool, session: Uuid) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO launch.launches (session_uuid, run_id, seat, backend, folder, opened, opened_at)
         SELECT session_uuid, run_id, seat, backend, folder, true, now()
           FROM launch.launches WHERE session_uuid = $1",
    )
    .bind(session)
    .execute(pool)
    .await?;
    Ok(())
}
