use super::policy::STEERER_WAKE_INTERVAL;
use super::*;
use crate::store::models::{ReminderSource, SELF_IDENTITY_ID_LINE, SELF_IDENTITY_MARKER};
use crate::store::retention::RetentionPolicy;
use crate::wire::system_reminder::{Producer, block};
use uuid::Uuid;

fn session() -> String {
    Uuid::new_v4().to_string()
}

fn lesson(payload: &str) -> SystemReminder {
    SystemReminder {
        source: ReminderSource::Lesson,
        payload: block(Producer::Lessons, payload),
    }
}

fn steerer(payload: &str) -> SystemReminder {
    SystemReminder {
        source: ReminderSource::Steerer {
            kind: "verifier".to_string(),
            intervention_uuid: Uuid::new_v4().to_string(),
            advisory: false,
        },
        payload: block(Producer::Steering, payload),
    }
}

fn mailbox(payload: &str) -> SystemReminder {
    SystemReminder {
        source: ReminderSource::SessionMailbox {
            message_uuid: Uuid::new_v4(),
            from_session_uuid: None,
        },
        payload: block(Producer::Mail, payload),
    }
}

fn request(thread: &str, text: &str) -> Vec<u8> {
    serde_json::json!({
        "thread": {"type": thread},
        "messages": [{"role": "user", "content": [{"type": "text", "text": text}]}]
    })
    .to_string()
    .into_bytes()
}

fn carried(session: &str, request_id: u64, thread: &str, text: &str) {
    let body = request(thread, text);
    crate::held_blocks::observe(session, request_id, &body, &body);
}

#[test]
fn a_lesson_block_the_session_holds_is_suppressed_as_already_held() {
    let gate = InjectionGate::default();
    let id = session();
    let reminder = lesson("five lessons, 6713 bytes");
    assert_eq!(gate.admit(&id, &reminder), Admission::DeliverAppendOnly);
    carried(&id, 100, "create", &format!("hi\n{}", reminder.payload));
    assert_eq!(
        gate.admit(&id, &reminder),
        Admission::Suppressed(ALREADY_HELD),
        "the same lesson frame must not reach the same thread root twice"
    );
}

#[test]
fn a_block_the_client_placed_counts_as_held_for_the_proxy() {
    let gate = InjectionGate::default();
    let id = session();
    let reminder = lesson("given by tether");
    let escaped = reminder.payload.replace('<', "&lt;");
    carried(&id, 110, "create", &format!("hi\n{escaped}"));
    assert_eq!(
        gate.admit(&id, &reminder),
        Admission::Suppressed(ALREADY_HELD)
    );
}

#[test]
fn a_held_block_goes_again_after_a_compaction_starts_a_new_root() {
    let gate = InjectionGate::default();
    let id = session();
    let reminder = lesson("cut off by compaction");
    carried(&id, 120, "create", &format!("hi\n{}", reminder.payload));
    carried(
        &id,
        130,
        "create",
        "This session is being continued from a previous conversation that ran out of context.",
    );
    assert_eq!(gate.admit(&id, &reminder), Admission::DeliverAppendOnly);
}

#[test]
fn a_recorded_delivery_is_held_before_the_next_request_carries_it() {
    let gate = InjectionGate::default();
    let id = session();
    let reminder = lesson("appended, not yet seen");
    gate.record_delivery(&id, &reminder);
    assert_eq!(
        gate.admit(&id, &reminder),
        Admission::Suppressed(ALREADY_HELD)
    );
}

#[test]
fn different_lesson_content_to_the_same_session_is_still_delivered() {
    let gate = InjectionGate::default();
    let id = session();
    gate.record_delivery(&id, &lesson("lesson set A"));
    assert_eq!(
        gate.admit(&id, &lesson("lesson set B")),
        Admission::DeliverAppendOnly
    );
}

#[test]
fn identical_lesson_content_to_a_different_session_is_still_delivered() {
    let gate = InjectionGate::default();
    let reminder = lesson("five lessons, 6713 bytes");
    gate.record_delivery(&session(), &reminder);
    assert_eq!(
        gate.admit(&session(), &reminder),
        Admission::DeliverAppendOnly,
        "the record is per session, never process-wide"
    );
}

#[test]
fn the_same_body_under_another_source_is_a_different_block() {
    let gate = InjectionGate::default();
    let id = session();
    let body = "same bytes, different source";
    gate.record_delivery(&id, &lesson(body));
    let recall = SystemReminder {
        source: ReminderSource::Recall,
        payload: block(Producer::Recall, body),
    };
    assert_eq!(gate.admit(&id, &recall), Admission::DeliverAppendOnly);
}

#[test]
fn proxy_authored_sources_are_never_permitted_to_wake_a_session() {
    let gate = InjectionGate::default();
    let id = session();
    for source in [
        ReminderSource::Lesson,
        ReminderSource::Recall,
        ReminderSource::Diagnostic,
        ReminderSource::SelfIdentity,
        ReminderSource::WorkspaceBriefing,
    ] {
        let reminder = SystemReminder {
            source,
            payload: "context".to_string(),
        };
        assert!(
            !gate.admit(&id, &reminder).may_wake(),
            "{:?} must take the append path, not the peer-framed push",
            reminder.source
        );
    }
}

#[test]
fn a_steerer_reminder_is_still_subject_to_its_wake_interval() {
    let gate = InjectionGate::default();
    let (id, other) = (session(), session());
    let first = steerer("focus on the ask");
    assert_eq!(gate.admit(&id, &first), Admission::DeliverAndWake);
    gate.record_wake(&id, &first);

    let second = steerer("a different nudge entirely");
    assert_eq!(
        gate.admit(&id, &second),
        Admission::DeliverWakeThrottled,
        "a second wake inside the window is deferred, not suppressed"
    );
    assert!(
        gate.admit(&id, &second).suppression_reason().is_none(),
        "a deliberate intervention still has to be delivered, by append or queue"
    );
    assert_eq!(
        gate.admit(&other, &second),
        Admission::DeliverAndWake,
        "the wake interval is per-session, not process-wide"
    );

    gate.backdate_wake(&id, &first, STEERER_WAKE_INTERVAL);
    assert_eq!(
        gate.admit(&id, &second),
        Admission::DeliverAndWake,
        "a wake older than the window no longer throttles"
    );
}

#[test]
fn repeated_steerer_content_is_never_suppressed_as_held() {
    let gate = InjectionGate::default();
    let id = session();
    let reminder = steerer("the very same nudge");
    for _ in 0..3 {
        assert!(gate.admit(&id, &reminder).suppression_reason().is_none());
        gate.record_delivery(&id, &reminder);
    }
}

#[test]
fn repeated_mailbox_content_is_never_suppressed_as_held() {
    let gate = InjectionGate::default();
    let id = session();
    let reminder = mailbox("peer says hello");
    for _ in 0..3 {
        assert_eq!(gate.admit(&id, &reminder), Admission::DeliverAndWake);
        gate.record_delivery(&id, &reminder);
    }
}

#[test]
fn mailbox_has_no_wake_interval_so_consecutive_wakes_are_permitted() {
    let gate = InjectionGate::default();
    let id = session();
    let reminder = mailbox("peer says hello");
    gate.record_wake(&id, &reminder);
    assert_eq!(gate.admit(&id, &reminder), Admission::DeliverAndWake);
}

#[test]
fn enqueue_if_admitted_drops_a_held_block_instead_of_delaying_it() {
    let gate = InjectionGate::default();
    let id = session();
    let mut store = RequestStore::new(RetentionPolicy::default());
    let reminder = lesson("five lessons, 6713 bytes");

    assert!(enqueue_if_admitted(
        &gate,
        &mut store,
        &id,
        reminder.clone()
    ));
    gate.record_delivery(&id, &reminder);

    assert!(
        !enqueue_if_admitted(&gate, &mut store, &id, reminder.clone()),
        "a suppressed reminder must not be queued for the next request either"
    );
    assert_eq!(store.claim_reminders(&id).len(), 1);
}

fn self_identity(session_id: &str) -> SystemReminder {
    SystemReminder {
        source: ReminderSource::SelfIdentity,
        payload: format!(
            "<system-reminder source=\"{SELF_IDENTITY_MARKER}\">\n{SELF_IDENTITY_ID_LINE}{session_id}\n</system-reminder>"
        ),
    }
}

fn body_with_text(text: &str) -> String {
    serde_json::json!({"messages": [{"role": "user", "content": text}]}).to_string()
}

#[test]
fn self_identity_is_suppressed_when_its_id_line_is_already_in_the_request() {
    let gate = InjectionGate::default();
    let reminder = self_identity("s-1");
    let body = body_with_text(&reminder.payload);

    assert_eq!(
        gate.admit_for_request(&session(), &reminder, body.as_bytes()),
        Admission::Suppressed(ALREADY_IN_REQUEST),
        "the identity block is still in context — do not repeat it"
    );
}

#[test]
fn self_identity_is_not_suppressed_by_a_quote_of_the_marker_alone() {
    let gate = InjectionGate::default();
    let reminder = self_identity("s-1");
    let body = body_with_text(&format!(
        "grep source=\"{SELF_IDENTITY_MARKER}\" in stage.rs"
    ));

    assert_eq!(
        gate.admit_for_request(&session(), &reminder, body.as_bytes()),
        Admission::DeliverAppendOnly,
        "a request that merely mentions the marker has not been told its own id"
    );
}

#[test]
fn self_identity_is_not_suppressed_by_another_sessions_id_line() {
    let gate = InjectionGate::default();
    let reminder = self_identity("s-1");
    let body = body_with_text(&self_identity("s-2").payload);

    assert_eq!(
        gate.admit_for_request(&session(), &reminder, body.as_bytes()),
        Admission::DeliverAppendOnly
    );
}

#[test]
fn self_identity_reinjects_once_its_id_line_drops_out_of_the_request() {
    let gate = InjectionGate::default();
    let id = session();
    let reminder = self_identity("s-1");
    let with_line = body_with_text(&reminder.payload);

    assert_eq!(
        gate.admit_for_request(&id, &reminder, with_line.as_bytes()),
        Admission::Suppressed(ALREADY_IN_REQUEST)
    );
    carried(&id, 140, "create", &format!("hi\n{}", reminder.payload));
    let compacted_away = body_with_text("no history left");
    assert_eq!(
        gate.admit_for_request(&id, &reminder, compacted_away.as_bytes()),
        Admission::Suppressed(ALREADY_HELD),
        "a continuation that sends only new messages still holds the identity"
    );
    carried(
        &id,
        150,
        "create",
        "This session is being continued from a previous conversation that ran out of context.",
    );
    assert_eq!(
        gate.admit_for_request(&id, &reminder, compacted_away.as_bytes()),
        Admission::DeliverAppendOnly,
        "once a compaction drops the identity from the thread root, it must reassert"
    );
}

#[test]
fn plain_admit_treats_self_identity_as_absent_with_no_body_to_check() {
    let gate = InjectionGate::default();
    let reminder = self_identity("s-1");
    assert_eq!(
        gate.admit(&session(), &reminder),
        Admission::DeliverAppendOnly
    );
}

#[test]
fn sweep_stale_leaves_a_map_under_the_threshold_alone() {
    let map: DashMap<String, Instant> = DashMap::new();
    for i in 0..10 {
        map.insert(
            format!("below-{i}"),
            Instant::now() - STALE_AFTER - Duration::from_secs(1),
        );
    }
    sweep_stale(&map);
    assert_eq!(map.len(), 10);
}

#[test]
fn sweep_stale_bounds_growth_past_the_threshold_and_keeps_fresh_entries() {
    let map: DashMap<String, Instant> = DashMap::new();
    for i in 0..SWEEP_THRESHOLD {
        map.insert(
            format!("stale-{i}"),
            Instant::now() - STALE_AFTER - Duration::from_secs(1),
        );
    }
    let fresh = "fresh-session".to_string();
    map.insert(fresh.clone(), Instant::now());
    assert!(map.len() > SWEEP_THRESHOLD);

    sweep_stale(&map);

    assert!(map.contains_key(&fresh));
    assert!(
        map.len() < SWEEP_THRESHOLD,
        "stale entries must be evicted once the map grows past the threshold: len={}",
        map.len()
    );
}
