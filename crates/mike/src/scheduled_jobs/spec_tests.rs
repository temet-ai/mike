use super::spec_of;
use crate::scheduled_jobs::TICK;
use crate::scheduled_jobs::jobs::AUDIT;
use crate::store::persistence::worker_leases::lease_timeout;

#[test]
fn weekly_job_record_follows_the_minute_tick_not_the_week() -> anyhow::Result<()> {
    let spec = spec_of(&AUDIT).ok_or_else(|| anyhow::anyhow!("the audit job has a spec"))?;
    let claimed_with = i32::try_from(lease_timeout(TICK).as_secs())?;
    assert!(spec.role.is_some(), "the audit job is leased");
    assert_eq!(spec.record_interval_secs(), 60);
    assert_eq!(spec.lease_timeout_secs(), Some(claimed_with));
    assert_eq!(spec.cadence.cadence_secs(), Some(7 * 86_400));
    assert!(spec.cadence.awaited_finish());
    Ok(())
}
