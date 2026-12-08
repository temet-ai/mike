use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use super::{PendingRequests, forward_fleet_events, is_fleet_event};
use crate::store::models::{ProxyEvent, RequestId};

fn text_delta(id: u64) -> ProxyEvent {
    ProxyEvent::TextDelta {
        id: RequestId::from_raw(id),
        text: "x".to_owned(),
    }
}

fn response_complete(id: u64) -> ProxyEvent {
    ProxyEvent::ResponseComplete {
        id: RequestId::from_raw(id),
        stop_reason: Some("end_turn".to_owned()),
        stop_details: None,
        usage: None,
    }
}

fn diagnostic_ready(id: u64) -> ProxyEvent {
    ProxyEvent::DiagnosticReady {
        id: RequestId::from_raw(id),
        count: 0,
        accumulated_text: String::new(),
    }
}

#[test]
fn is_fleet_event_stream_deltas_rejected() {
    assert!(!is_fleet_event(&text_delta(1)));
    assert!(is_fleet_event(&response_complete(1)));
    assert!(is_fleet_event(&diagnostic_ready(1)));
}

#[tokio::test(flavor = "current_thread")]
async fn forward_fleet_events_busy_consumer_keeps_turn_events() -> anyhow::Result<()> {
    let (bus_tx, bus_rx) = broadcast::channel::<ProxyEvent>(16);
    let (fleet_tx, mut fleet_rx) = mpsc::channel(64);
    let shutdown = CancellationToken::new();
    let forwarder = tokio::spawn(forward_fleet_events(bus_rx, fleet_tx, shutdown.clone()));
    tokio::task::yield_now().await;

    bus_tx.send(response_complete(7))?;
    for n in 0..2_000u64 {
        bus_tx.send(text_delta(n))?;
        if n % 8 == 0 {
            tokio::task::yield_now().await;
        }
    }
    bus_tx.send(diagnostic_ready(7))?;
    drop(bus_tx);
    forwarder.await?;

    let Some(first) = fleet_rx.recv().await else {
        anyhow::bail!("ResponseComplete was not forwarded");
    };
    assert!(matches!(first, ProxyEvent::ResponseComplete { id, .. } if id.as_u64() == 7));
    let Some(second) = fleet_rx.recv().await else {
        anyhow::bail!("DiagnosticReady was not forwarded");
    };
    assert!(matches!(second, ProxyEvent::DiagnosticReady { id, .. } if id.as_u64() == 7));
    assert!(fleet_rx.recv().await.is_none());
    Ok(())
}

#[test]
fn pending_requests_unpaired_halves_evicted_at_cap() {
    let mut pending = PendingRequests::default();
    for id in 0..100u64 {
        pending.entry(id, 10).response_complete = true;
    }
    assert_eq!(pending.buf.len(), 10);
    assert!(pending.buf.contains_key(&99));
    assert!(!pending.buf.contains_key(&0));
    assert!(pending.order.len() <= 20);
}

#[test]
fn pending_requests_existing_entry_kept_when_completed() {
    let mut pending = PendingRequests::default();
    pending.entry(1, 2).response_complete = true;
    pending.entry(2, 2);
    pending.entry(1, 2).diagnostics = Some(Vec::new());
    assert!(pending.buf.get(&1).is_some_and(|b| b.is_ready()));
}
