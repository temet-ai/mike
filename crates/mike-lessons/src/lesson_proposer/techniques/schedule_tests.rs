use super::*;

#[test]
fn due_waits_an_hour_after_the_last_search() {
    let first = Instant::now();
    assert!(due(None, first));
    assert!(!due(Some(first), first + SEARCH_EVERY / 2));
    assert!(due(Some(first), first + SEARCH_EVERY));
}
