use std::time::Instant;

use bytes::Bytes;
use tokio::sync::{broadcast, mpsc};

use crate::store::models::{ProxyEvent, RequestId};
use crate::wire::sse_message::SseReplyAssembler;

mod decoder;
pub mod events;
pub mod publish;

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

use decoder::{SseDecoder, SseEvent};
use publish::PublishCtx;

pub async fn run_parser(
    parser_rx: mpsc::Receiver<Bytes>,
    request_id: RequestId,
    event_tx: broadcast::Sender<ProxyEvent>,
    store_tx: mpsc::Sender<ProxyEvent>,
) {
    parse_events(parser_rx, request_id, event_tx, store_tx).await;
}

pub async fn run_parser_returning_reply(
    parser_rx: mpsc::Receiver<Bytes>,
    request_id: RequestId,
    event_tx: broadcast::Sender<ProxyEvent>,
    store_tx: mpsc::Sender<ProxyEvent>,
) -> Option<serde_json::Value> {
    parse_events(parser_rx, request_id, event_tx, store_tx).await
}

async fn parse_events(
    mut parser_rx: mpsc::Receiver<Bytes>,
    request_id: RequestId,
    event_tx: broadcast::Sender<ProxyEvent>,
    store_tx: mpsc::Sender<ProxyEvent>,
) -> Option<serde_json::Value> {
    let mut decoder = SseDecoder::default();
    let mut current_block_type: Option<String> = None;
    let mut reply = SseReplyAssembler::default();

    let mut last_shed_at: Option<Instant> = None;

    while let Some(chunk) = parser_rx.recv().await {
        for event in decoder.push(&chunk) {
            let mut ctx = PublishCtx {
                event_tx: &event_tx,
                store_tx: &store_tx,
                request_id,
                last_shed_at: &mut last_shed_at,
            };
            process_one_event(&event, &mut ctx, &mut current_block_type, &mut reply).await;
        }
    }
    tracing::debug!(request_id = %request_id, "parser task finished");
    reply.finish()
}

async fn process_one_event(
    event: &SseEvent,
    ctx: &mut PublishCtx<'_>,
    current_block_type: &mut Option<String>,
    reply: &mut SseReplyAssembler,
) {
    reply.apply_data(&event.data);
    events::handle_event(&event.event, &event.data, ctx, current_block_type).await;
}
