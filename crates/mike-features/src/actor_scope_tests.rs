use chrono::{TimeZone, Utc};

use super::ActorScope;
use crate::session_state::actors::{DAY, PEOPLE, Policy};

const WINDOWED: Policy = Policy::new("session_judge", PEOPLE).within(DAY);

#[test]
fn actor_scope_of_windowed_policy_names_its_kinds_and_floor() -> anyhow::Result<()> {
    let now = Utc
        .with_ymd_and_hms(2026, 12, 9, 12, 0, 0)
        .single()
        .ok_or_else(|| anyhow::anyhow!("fixed time"))?;
    let scope = ActorScope::of(&WINDOWED, now);
    assert_eq!(scope.kinds, vec!["interactive", "stage", "unknown"]);
    assert_eq!(scope.active_since, Some(now - chrono::Duration::hours(24)));
    Ok(())
}

#[test]
fn actor_scope_every_session_has_every_kind_and_no_floor() {
    let scope = ActorScope::every_session();
    assert_eq!(
        scope.kinds.len(),
        crate::session_state::SessionKind::ALL.len()
    );
    assert_eq!(scope.active_since, None);
}
