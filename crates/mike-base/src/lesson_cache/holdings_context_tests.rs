use chrono::{DateTime, Duration, Utc};

use super::{HeldRow, SessionHoldings};
use crate::session_state::contexts::{ContextCause, ContextRow};
use crate::session_state::current;

fn session() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn context_from(session: &str, id: i64, began_at: DateTime<Utc>) {
    current::remember(
        session,
        ContextRow {
            id,
            began_at,
            cause: ContextCause::Compacted,
            summary_sha256: Some(vec![u8::try_from(id).unwrap_or(0); 32]),
        },
    );
}

fn request(thread: &str, text: &str) -> Vec<u8> {
    serde_json::json!({
        "thread": {"type": thread},
        "messages": [{"role": "user", "content": [{"type": "text", "text": text}]}]
    })
    .to_string()
    .into_bytes()
}

#[test]
fn lesson_held_in_old_context_is_offerable_after_compaction() {
    let holdings = SessionHoldings::default();
    let session = session();
    context_from(&session, 1, Utc::now() - Duration::hours(1));
    assert_eq!(holdings.hold(&session, &[(7, 1)]), vec![(7, 1)]);
    assert!(holdings.holds(&session, 7, 1));
    context_from(&session, 2, Utc::now() + Duration::seconds(1));
    assert!(
        !holdings.holds(&session, 7, 1),
        "a context that began after the hold makes the lesson offerable"
    );
    assert_eq!(
        holdings.hold(&session, &[(7, 1)]),
        vec![(7, 1)],
        "holding it again in the new context is a new placement"
    );
}

#[test]
fn lesson_held_across_whole_resends() {
    let holdings = SessionHoldings::default();
    let session = session();
    context_from(&session, 1, Utc::now() - Duration::minutes(5));
    holdings.hold(&session, &[(7, 1)]);
    let first = request("create", "start");
    crate::held_blocks::observe(&session, 10, &first, &first);
    for id in 11..20 {
        let whole = request("create", "start");
        crate::held_blocks::observe(&session, id, &whole, &whole);
    }
    assert!(holdings.holds(&session, 7, 1));
    assert!(holdings.hold(&session, &[(7, 1)]).is_empty());
}

#[test]
fn old_row_held_at_counts_until_compaction() {
    let holdings = SessionHoldings::default();
    let session = session();
    let held_at = Utc::now() - Duration::hours(3);
    holdings.apply_held_rows(vec![HeldRow {
        session: session.clone(),
        lesson_id: 9,
        revision: 2,
        carrier: None,
        held_at,
    }]);
    context_from(&session, 1, held_at - Duration::hours(1));
    assert!(holdings.holds(&session, 9, 2));
    context_from(&session, 2, held_at + Duration::minutes(30));
    assert!(!holdings.holds(&session, 9, 2));
}

#[test]
fn lesson_held_again_before_its_context_is_cached_stays_held() {
    let holdings = SessionHoldings::default();
    let session = session();
    holdings.apply_held_rows(vec![HeldRow {
        session: session.clone(),
        lesson_id: 6,
        revision: 1,
        carrier: None,
        held_at: Utc::now() - Duration::hours(1),
    }]);
    assert!(
        holdings.hold(&session, &[(6, 1)]).is_empty(),
        "the same placement again is not new while no later context is known"
    );
    context_from(&session, 4, Utc::now() - Duration::minutes(1));
    assert!(
        holdings.holds(&session, 6, 1),
        "the placement made just before the new context was cached counts in that context"
    );
}

#[test]
fn lesson_placed_by_client_before_proxy_sighting_stays_held() {
    let holdings = SessionHoldings::default();
    let session = session();
    let previous_completion = Utc::now() - Duration::seconds(2);
    holdings.hold(&session, &[(4, 1)]);
    context_from(&session, 3, previous_completion);
    assert!(
        holdings.holds(&session, 4, 1),
        "the proxy's context begins at the previous request's completion, before the placement"
    );
}

#[test]
fn current_context_unknown_keeps_lesson_held() {
    let holdings = SessionHoldings::default();
    let session = session();
    holdings.apply_held_rows(vec![HeldRow {
        session: session.clone(),
        lesson_id: 5,
        revision: 1,
        carrier: None,
        held_at: Utc::now() - Duration::days(3),
    }]);
    assert!(!current::known(&session));
    assert!(holdings.holds(&session, 5, 1));
}
