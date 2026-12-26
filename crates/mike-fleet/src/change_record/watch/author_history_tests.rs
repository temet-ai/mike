use super::*;

fn change(id: i64, checkout: &str, seconds: i64) -> PastChange {
    PastChange {
        id,
        checkout: checkout.to_owned(),
        path: "a.rs".to_owned(),
        before_sha: None,
        after_sha: "aa".to_owned(),
        at: DateTime::UNIX_EPOCH + Duration::seconds(seconds),
    }
}

#[test]
fn a_burst_of_one_checkout_gives_one_change_a_minute() {
    let kept = one_a_minute(vec![
        change(9, "/w/a", 125),
        change(8, "/w/a", 121),
        change(7, "/w/b", 121),
        change(6, "/w/a", 119),
    ]);
    let ids: Vec<i64> = kept.iter().map(|change| change.id).collect();
    assert_eq!(ids, [9, 7, 6]);
}

#[test]
fn a_past_change_is_looked_at_with_the_window_it_had() {
    let burst = burst_of(&change(9, "/w/a", 125));
    let at = DateTime::UNIX_EPOCH + Duration::seconds(125);
    assert_eq!(burst.windows.changed_at, at);
    assert_eq!(burst.windows.shells_from, at - Duration::seconds(2));
    assert!(burst.placed.late && burst.placed.by_present_folder());
}
