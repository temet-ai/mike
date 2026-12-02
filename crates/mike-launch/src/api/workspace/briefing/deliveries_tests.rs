use chrono::{Duration, Utc};
use uuid::Uuid;

use super::RosterDeliveries;
use crate::api::workspace::briefing::RosterDelivery;
use crate::api::workspace::roster::RosterEntryDto;

fn captured_peer() -> RosterEntryDto {
    let now = Utc::now();
    RosterEntryDto {
        observation: None,
        session_id: Uuid::new_v4(),
        is_self: false,
        cwd: "/repo".to_string(),
        worktree: None,
        registered_via: "hook".to_string(),
        registered_at: now.to_rfc3339(),
        lease_expires_at: (now + Duration::minutes(10)).to_rfc3339(),
        released_at: None,
        liveness: "live",
        name: None,
        role: None,
        instructions: None,
        goal: None,
        next_steps: None,
        busy: false,
        last_request_at: Some(now.to_rfc3339()),
        newest_request_number: Some(1),
        machine: None,
        channel_present: false,
        channel_cse_id: None,
        heartbeat_age_seconds: None,
        heartbeat_interval_seconds: None,
        idle_seconds: None,
        session_state: None,
        session_state_at: None,
        reply_channel_open: false,
        reply_channel_opened_at: None,
        last_inbound_message_at: None,
        post_turn_summary: None,
        post_turn_summary_at: None,
        client_version: None,
        liveness_source: "lease",
    }
}

#[test]
fn next_for_proxy_without_a_record_sends_the_full_roster() {
    let deliveries = RosterDeliveries::default();
    let roster = vec![captured_peer()];
    let delivery = deliveries.next_for_proxy("s", true, &roster, Utc::now());
    assert!(
        delivery.is_full(),
        "a proxy restart forgets the record: {delivery:?}"
    );
}

#[test]
fn next_for_proxy_after_its_own_delivery_sends_nothing_unchanged() -> anyhow::Result<()> {
    let deliveries = RosterDeliveries::default();
    let roster = vec![captured_peer()];
    let first = deliveries.next_for_proxy("s", false, &roster, Utc::now());
    let Some(update) = first.update() else {
        anyhow::bail!("the first delivery must carry a roster");
    };
    deliveries.record_proxy_delivery("s", update.delivered.clone());
    assert_eq!(
        deliveries.next_for_proxy("s", false, &roster, Utc::now()),
        RosterDelivery::Unchanged
    );
    Ok(())
}

#[test]
fn next_for_client_records_so_a_second_call_sends_nothing_unchanged() {
    let deliveries = RosterDeliveries::default();
    let roster = vec![captured_peer()];
    assert!(
        deliveries
            .next_for_client("s", &roster, Utc::now())
            .is_full()
    );
    assert!(deliveries.has_delivered("s"));
    assert_eq!(
        deliveries.next_for_client("s", &roster, Utc::now()),
        RosterDelivery::Unchanged
    );
}

#[test]
fn next_for_proxy_client_roster_in_the_body_counts_as_delivered() {
    let deliveries = RosterDeliveries::default();
    let roster = vec![captured_peer()];
    let _ = deliveries.next_for_client("s", &roster, Utc::now());
    assert_eq!(
        deliveries.next_for_proxy("s", true, &roster, Utc::now()),
        RosterDelivery::Unchanged
    );
    assert_eq!(
        deliveries.next_for_proxy("s", false, &roster, Utc::now()),
        RosterDelivery::Unchanged,
        "once seen in a body the client's roster stays delivered"
    );
}

#[test]
fn next_for_proxy_client_roster_that_never_arrived_is_sent_in_full() {
    let deliveries = RosterDeliveries::default();
    let roster = vec![captured_peer()];
    let _ = deliveries.next_for_client("s", &roster, Utc::now());
    assert!(
        deliveries
            .next_for_proxy("s", false, &roster, Utc::now())
            .is_full()
    );
}

#[test]
fn next_for_client_after_a_proxy_delivery_sends_only_the_change() -> anyhow::Result<()> {
    let deliveries = RosterDeliveries::default();
    let mut roster = vec![captured_peer()];
    let first = deliveries.next_for_proxy("s", false, &roster, Utc::now());
    let Some(update) = first.update() else {
        anyhow::bail!("the first delivery must carry a roster");
    };
    deliveries.record_proxy_delivery("s", update.delivered.clone());
    let joined = captured_peer();
    roster.push(joined.clone());
    let RosterDelivery::Changes(changes) = deliveries.next_for_client("s", &roster, Utc::now())
    else {
        anyhow::bail!("a joined peer must be sent as a change");
    };
    assert!(changes.text.contains(&joined.session_id.to_string()));
    assert!(!changes.text.contains(&roster[0].session_id.to_string()));
    Ok(())
}
