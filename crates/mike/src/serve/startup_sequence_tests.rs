use super::{PLATFORM_NOFILE_CEILING, raise_open_file_limit, target_soft_nofile};

#[test]
fn target_soft_nofile_launchd_default_raises_to_hard() {
    assert_eq!(target_soft_nofile(256, 4_096, 10_240), Some(4_096));
}

#[test]
fn target_soft_nofile_unlimited_hard_caps_at_ceiling() {
    assert_eq!(target_soft_nofile(256, u64::MAX, 10_240), Some(10_240));
}

#[test]
fn target_soft_nofile_already_at_hard_returns_none() {
    assert_eq!(target_soft_nofile(4_096, 4_096, 10_240), None);
}

#[test]
fn target_soft_nofile_soft_above_ceiling_returns_none() {
    assert_eq!(target_soft_nofile(65_536, u64::MAX, 10_240), None);
}

#[test]
fn raise_open_file_limit_at_start_lifts_soft_to_hard_or_ceiling() {
    use rustix::process::{Resource, getrlimit};
    raise_open_file_limit();
    let limit = getrlimit(Resource::Nofile);
    let soft = limit.current.unwrap_or(u64::MAX);
    let hard = limit.maximum.unwrap_or(u64::MAX);
    assert!(
        soft >= hard.min(PLATFORM_NOFILE_CEILING),
        "soft limit {soft} stayed below hard {hard} capped at {PLATFORM_NOFILE_CEILING}"
    );
}
