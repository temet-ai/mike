use super::*;

fn after(start: Instant, seconds: u64) -> Instant {
    start + Duration::from_secs(seconds)
}

#[test]
fn what_was_read_is_read_again_after_ten_minutes_and_not_used_after_thirty() {
    let (mut lent, start) = (Lent::default(), Instant::now());
    assert!(lent.due(start));
    lent.replace([(1, "one"), (2, "two")].into_iter(), start);
    assert_eq!(
        (lent.due(after(start, 599)), lent.due(after(start, 600))),
        (false, true)
    );
    assert_eq!(lent.get(1, after(start, 1_799)), Some(&"one"));
    assert_eq!(lent.get(1, after(start, 1_800)), None);
    lent.forget(&[1]);
    assert_eq!(
        (lent.get(1, start), lent.get(2, start)),
        (None, Some(&"two"))
    );
}

#[test]
fn what_cannot_be_read_again_is_gone_at_once_and_tried_again_after_a_minute() {
    let (mut lent, start) = (Lent::default(), Instant::now());
    lent.replace([(1, "one")].into_iter(), start);
    lent.lose(after(start, 600));
    assert_eq!(lent.get(1, after(start, 600)), None);
    assert_eq!(
        (lent.due(after(start, 659)), lent.due(after(start, 660))),
        (false, true)
    );
    lent.replace([(1, "again")].into_iter(), after(start, 660));
    assert_eq!(lent.get(1, after(start, 661)), Some(&"again"));
    assert!(!lent.due(after(start, 1_259)));
}
