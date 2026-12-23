use bytes::Bytes;
use tokio::sync::mpsc;

use super::frames::SseFramer;
use super::reader::{next_while_read, while_read};
use super::stitch::{self, Stitcher};
use crate::state::AppState;
use crate::store::models::RequestId;

type ClientTx = mpsc::Sender<Result<Bytes, std::io::Error>>;

pub fn spawn_stitched_tee(
    state: &AppState,
    upstream_resp: reqwest::Response,
    body_tx: ClientTx,
    request_id: RequestId,
    stitcher: Stitcher,
) {
    let (parser_tx, parser_rx) = mpsc::channel::<Bytes>(64);
    let (store_event_tx, store_event_rx) = tokio::sync::mpsc::channel(512);

    crate::observability::spans::spawn_tracked(
        &state.tracker,
        stitch_to_client_and_parser(upstream_resp, body_tx, parser_tx, stitcher),
    );
    crate::observability::spans::spawn_tracked(
        &state.tracker,
        crate::sse::parser::run_parser(
            parser_rx,
            request_id,
            state.event_tx.clone(),
            store_event_tx,
        ),
    );
    crate::store::updater::spawn_store_updater(
        crate::store::updater::StoreUpdaterSpawnArgs {
            store: state.store.clone(),
            event_rx: store_event_rx,
            request_id,
            in_flight: state.in_flight.clone(),
            persist: state.persist().cloned(),
            response_hook: state
                .lesson_hooks()
                .response_hook(&state.config(), Some(state.in_force.toggles().harvester)),
        },
        &state.tracker,
    );
}

async fn stitch_to_client_and_parser(
    upstream_resp: reqwest::Response,
    body_tx: ClientTx,
    parser_tx: mpsc::Sender<Bytes>,
    mut stitcher: Stitcher,
) {
    let status = upstream_resp.status();
    if !status.is_success() {
        let Some(body) = while_read(upstream_resp.bytes(), &body_tx).await else {
            return;
        };
        let body = body.unwrap_or_default();
        let _ = parser_tx.send(body.clone()).await;
        let _ = body_tx
            .send(Ok(stitch::upstream_error_frame(status.as_u16(), &body)))
            .await;
        return;
    }

    let mut stream = upstream_resp.bytes_stream();
    let mut framer = SseFramer::default();
    let mut parser_alive = true;
    while let Some(chunk_result) = next_while_read(&mut stream, &body_tx).await {
        let chunk = match chunk_result {
            Ok(chunk) => chunk,
            Err(e) => {
                let _ = body_tx
                    .send(Err(std::io::Error::new(
                        std::io::ErrorKind::BrokenPipe,
                        e.to_string(),
                    )))
                    .await;
                return;
            }
        };
        if parser_alive && parser_tx.send(chunk.clone()).await.is_err() {
            parser_alive = false;
        }
        if !send_stitched(&mut framer, &chunk, &mut stitcher, &body_tx).await {
            return;
        }
    }
    let remainder = framer.take_remainder();
    if !remainder.is_empty() {
        let _ = body_tx.send(Ok(remainder)).await;
    }
}

async fn send_stitched(
    framer: &mut SseFramer,
    chunk: &[u8],
    stitcher: &mut Stitcher,
    body_tx: &ClientTx,
) -> bool {
    for frame in framer.push(chunk) {
        let Some(out) = stitcher.stitch(frame) else {
            continue;
        };
        if body_tx.send(Ok(out)).await.is_err() {
            return false;
        }
    }
    true
}
