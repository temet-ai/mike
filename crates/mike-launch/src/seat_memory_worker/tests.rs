use super::{BACKSTOP, RefreshMark};
use crate::store::persistence::seat_memory::SeatMemoryScope::{AllProjects, DirtyProjects};
use std::time::Duration;
use tokio::time::Instant;

#[test]
fn refresh_mark_never_refreshed_rebuilds_all_projects() {
    assert_eq!(RefreshMark::default().due(0, Instant::now()), Some(AllProjects));
}

#[test]
fn refresh_mark_same_generation_within_backstop_is_not_due() {
    let now = Instant::now();
    let mut mark = RefreshMark::default();
    mark.record(7, AllProjects, now);
    assert_eq!(mark.due(7, now + Duration::from_secs(60)), None);
}

#[test]
fn refresh_mark_moved_generation_rebuilds_dirty_projects() {
    let now = Instant::now();
    let mut mark = RefreshMark::default();
    mark.record(7, AllProjects, now);
    assert_eq!(mark.due(8, now + Duration::from_secs(1)), Some(DirtyProjects));
}

#[test]
fn refresh_mark_same_generation_after_backstop_rebuilds_all_projects() {
    let now = Instant::now();
    let mut mark = RefreshMark::default();
    mark.record(7, AllProjects, now);
    assert_eq!(mark.due(7, now + BACKSTOP), Some(AllProjects));
}

#[test]
fn refresh_mark_moved_generation_after_backstop_rebuilds_all_projects() {
    let now = Instant::now();
    let mut mark = RefreshMark::default();
    mark.record(7, AllProjects, now);
    assert_eq!(mark.due(8, now + BACKSTOP), Some(AllProjects));
}

#[test]
fn refresh_mark_dirty_refreshes_do_not_postpone_the_backstop() {
    let now = Instant::now();
    let mut mark = RefreshMark::default();
    mark.record(7, AllProjects, now);
    mark.record(8, DirtyProjects, now + BACKSTOP / 2);
    assert_eq!(mark.due(8, now + BACKSTOP), Some(AllProjects));
}

#[test]
fn refresh_mark_dirty_refresh_records_the_generation() {
    let now = Instant::now();
    let mut mark = RefreshMark::default();
    mark.record(7, AllProjects, now);
    mark.record(8, DirtyProjects, now + Duration::from_secs(30));
    assert_eq!(mark.due(8, now + Duration::from_secs(60)), None);
}
