use super::{already_present_ids, tagged_in_body};
use crate::lesson_worker::LessonSnapshot;

fn snapshot() -> LessonSnapshot {
    LessonSnapshot::from_pairs([(
        "/repo".to_owned(),
        vec![(
            "correction".to_owned(),
            "run make fmt before committing".to_owned(),
        )],
    )])
}

#[test]
fn tagged_in_body_tag_seen_on_an_earlier_request_stays_held_on_a_continuation() {
    let snapshot = snapshot();
    let first = br#"{"messages":[{"role":"user","content":"start"},{"role":"assistant","content":[{"type":"text","text":"<system-reminder>\n[lesson:1 rev:1] [correction] run make fmt before committing\n</system-reminder>"}]}]}"#;
    let continuation = br#"{"thread":{"type":"continue","previous_message_id":"msg_1"},"messages":[{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}]}"#;

    let tagged = tagged_in_body(&snapshot, "s-held", "/repo", first);
    assert_eq!(tagged, vec![(1, 1)]);
    snapshot.relevance.holdings().hold("s-held", &tagged);

    assert!(tagged_in_body(&snapshot, "s-held", "/repo", continuation).is_empty());
    assert_eq!(already_present_ids(&snapshot, "s-held", "/repo"), vec![1]);
}
