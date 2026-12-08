use chrono::{TimeDelta, Utc};

use super::*;

fn topics(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

fn mapped(topic: &str) -> Known {
    Known::Mapped(topic.to_owned())
}

#[test]
fn recall_topic_expiry_and_cap_match_old_store() {
    let memory = RecallTopics::default();
    let now = Utc::now();
    memory.put(1, "deploy", mapped("deploying"), now);
    memory.put(1, "zzz", Known::Unmapped, now);
    assert_eq!(MAPPING_LIFETIME, TimeDelta::hours(24));
    assert_eq!(UNMAPPED_LIFETIME, TimeDelta::hours(1));
    assert_eq!(CAPACITY, 2_000);
    let almost_an_hour = now + UNMAPPED_LIFETIME - TimeDelta::seconds(1);
    assert_eq!(memory.get(1, "zzz", almost_an_hour), Some(Known::Unmapped));
    assert_eq!(memory.get(1, "zzz", now + UNMAPPED_LIFETIME), None);
    let almost_a_day = now + MAPPING_LIFETIME - TimeDelta::seconds(1);
    assert_eq!(
        memory.get(1, "deploy", almost_a_day),
        Some(mapped("deploying"))
    );
    assert_eq!(memory.get(1, "deploy", now + MAPPING_LIFETIME), None);

    let capped = RecallTopics::default();
    for index in 0..CAPACITY {
        let at = now + TimeDelta::milliseconds(i64::try_from(index).unwrap_or(0));
        capped.put(1, &format!("t{index}"), Known::Unmapped, at);
    }
    let later = now + TimeDelta::seconds(10);
    capped.put(1, "fresh", mapped("m"), later);
    assert_eq!(capped.len(), CAPACITY);
    assert_eq!(capped.get(1, "t0", later), None);
    assert!(capped.get(1, "t1", later).is_some());
    assert!(capped.get(1, "fresh", later).is_some());

    let expired = RecallTopics::default();
    for index in 0..CAPACITY {
        expired.put(1, &format!("t{index}"), Known::Unmapped, now);
    }
    expired.put(
        1,
        "fresh",
        Known::Unmapped,
        now + UNMAPPED_LIFETIME + TimeDelta::seconds(1),
    );
    assert_eq!(expired.len(), 1);
}

#[test]
fn get_same_topic_in_another_project_returns_nothing() {
    let memory = RecallTopics::default();
    let now = Utc::now();
    memory.put(1, "deploy", mapped("deploying"), now);
    assert_eq!(memory.get(2, "deploy", now), None);
}

#[test]
fn put_existing_key_at_capacity_replaces_without_dropping_another() {
    let memory = RecallTopics::default();
    let start = Utc::now();
    for index in 0..CAPACITY {
        memory.put(1, &format!("t{index}"), Known::Unmapped, start);
    }
    memory.put(1, "t0", mapped("m"), start);
    assert_eq!(memory.len(), CAPACITY);
    assert_eq!(memory.get(1, "t0", start), Some(mapped("m")));
}

#[test]
fn expand_typed_topic_with_a_mapping_adds_the_mapped_topic_after_the_typed_one() {
    let memory = RecallTopics::default();
    let now = Utc::now();
    memory.put(1, "deploy", mapped("deploying"), now);
    memory.put(1, "zzz", Known::Unmapped, now);
    let read = memory.expand(1, &topics(&["deploy", "zzz", "other"]), now);
    assert_eq!(read, topics(&["deploy", "zzz", "other", "deploying"]));
}

#[test]
fn expand_mapped_topic_already_typed_is_not_repeated() {
    let memory = RecallTopics::default();
    let now = Utc::now();
    memory.put(1, "deploy", mapped("deploying"), now);
    let read = memory.expand(1, &topics(&["deploy", "deploying"]), now);
    assert_eq!(read, topics(&["deploy", "deploying"]));
}

#[test]
fn unasked_leaves_out_topics_with_a_live_answer_of_either_kind() {
    let memory = RecallTopics::default();
    let now = Utc::now();
    memory.put(1, "deploy", mapped("deploying"), now);
    memory.put(1, "zzz", Known::Unmapped, now);
    let asked = memory.unasked(1, &topics(&["deploy", "zzz", "new"]), now);
    assert_eq!(asked, topics(&["new"]));
}

#[test]
fn replace_drops_expired_rows_and_keeps_accepted_uncommitted_entries() {
    let memory = RecallTopics::default();
    let (writer, _accepted) = tokio::sync::mpsc::unbounded_channel();
    assert!(memory.attach_writer(writer));
    let now = Utc::now();
    memory.put(1, "mine", mapped("ours"), now);
    memory.replace(
        vec![
            TopicRow {
                project_id: 1,
                topic: "theirs".to_owned(),
                mapped: Some("loaded".to_owned()),
                seen_at: now,
            },
            TopicRow {
                project_id: 1,
                topic: "stale".to_owned(),
                mapped: None,
                seen_at: now - UNMAPPED_LIFETIME - TimeDelta::seconds(1),
            },
        ],
        now,
    );
    assert_eq!(memory.get(1, "mine", now), Some(mapped("ours")));
    assert_eq!(memory.get(1, "theirs", now), Some(mapped("loaded")));
    assert_eq!(memory.get(1, "stale", now), None);
    assert_eq!(memory.pending(), 1);
}
