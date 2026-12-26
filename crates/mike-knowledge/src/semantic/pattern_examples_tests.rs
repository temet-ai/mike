use super::*;

#[test]
fn naming_a_group_is_noted_and_never_taken_for_the_operators_own_answer() {
    let seen = observation(&NamedMember {
        group_id: 4,
        pattern: "wrong-file".to_owned(),
        decided_at: DateTime::UNIX_EPOCH,
        item_id: 12,
    });
    assert_eq!(seen.writer, "unknown");
    assert!(seen.assisted && seen.partial);
    assert_eq!(seen.item_key, "correction:12");
}
