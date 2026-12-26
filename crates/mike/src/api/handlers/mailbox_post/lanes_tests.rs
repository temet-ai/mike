use super::*;
use futures::FutureExt as _;

#[test]
fn turn_waits_for_every_earlier_one_of_its_session_and_for_no_other() {
    let lanes = Arc::new(Lanes::default());
    let (seat, other) = (Uuid::new_v4(), Uuid::new_v4());
    let first = lanes.enter(seat);
    let second = lanes.enter(seat);
    let third = lanes.enter(seat);
    let elsewhere = lanes.enter(other);
    assert!(!first.is_behind() && !elsewhere.is_behind());
    assert!(second.is_behind() && third.is_behind());
    assert!(elsewhere.arrives().now_or_never().is_some());
    drop(second);
    assert!(third.arrives().now_or_never().is_none());
    drop(first);
    assert!(third.arrives().now_or_never().is_some());
    assert!(!third.is_behind());
}
