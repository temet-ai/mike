use chrono::{Duration, Utc};

#[test]
fn standing_window_reads_only_turns_closed_since_the_last_covered_pass() -> anyhow::Result<()> {
    use super::standing_window;
    let now = Utc::now();
    let before = now - Duration::minutes(super::SETTLE_MINUTES);
    let lookback = now - Duration::days(super::STANDING_LOOKBACK_DAYS);

    assert_eq!(standing_window(now, None), (lookback, before));

    let covered = before - Duration::minutes(10);
    let (from, until) = standing_window(now, Some(covered));
    assert_eq!(until, before);
    assert_eq!(
        from,
        covered - Duration::minutes(super::STANDING_OVERLAP_MINUTES)
    );
    anyhow::ensure!(
        until - from <= Duration::hours(2),
        "a pass ten minutes after the last one must not re-read the 3-day lookback: {from}..{until}"
    );

    let stale = now - Duration::days(30);
    assert_eq!(standing_window(now, Some(stale)), (lookback, before));
    let ahead = now + Duration::hours(1);
    assert_eq!(standing_window(now, Some(ahead)), (lookback, before));
    Ok(())
}

fn every_tick() -> Vec<super::Tick> {
    use super::{Pass, Tick};
    let all = [
        Tick::Off,
        Tick::NotAdmitted(crate::worker_state::Skip::LeaseHeldElsewhere.into()),
        Tick::NoClient,
        Tick::Ran(Pass::default()),
    ];
    for tick in &all {
        match tick {
            Tick::Off | Tick::NotAdmitted(_) | Tick::NoClient | Tick::Ran(_) => {}
        }
    }
    all.to_vec()
}

#[test]
fn closed_gate_with_judging_on_and_the_lease_held_opens_whatever_the_hour_or_traffic()
-> anyhow::Result<()> {
    use super::{Tick, closed_gate, skip_of};
    use crate::memory_workers::Skip;

    use crate::worker_state::{Refusal, Skip as Reason};
    assert_eq!(closed_gate(true, Ok(())), None);
    assert_eq!(closed_gate(false, Ok(())), Some(Tick::Off));
    for reason in [
        Reason::LeaseHeldElsewhere.into(),
        Reason::MachineFenced.into(),
        Reason::NewerBuild.into(),
        Refusal::cannot_serve("no model"),
        Reason::StateUnavailable.into(),
    ] {
        assert_eq!(closed_gate(false, Err(reason.clone())), Some(Tick::Off));
        let tick = closed_gate(true, Err(reason.clone()))
            .ok_or_else(|| anyhow::anyhow!("admission opened"))?;
        assert_eq!(skip_of(tick).map_err(Skip::recorded), Err(reason));
    }

    for tick in every_tick() {
        let skip = skip_of(tick.clone()).err();
        anyhow::ensure!(
            !matches!(skip, Some(Skip::Busy | Skip::OutsideWindow)),
            "supply verdicts are side calls on the steerer key; {tick:?} must not wait on operator idleness or a night window"
        );
    }

    let passes_per_day = 86_400 / i64::try_from(super::TICK_INTERVAL.as_secs())?;
    let busy_day_supplies = 1_076;
    anyhow::ensure!(
        super::LIVE_BATCH_LIMIT * passes_per_day >= 2 * busy_day_supplies,
        "{} passes of {} cannot keep up with {busy_day_supplies} supplies a day",
        passes_per_day,
        super::LIVE_BATCH_LIMIT
    );
    Ok(())
}
