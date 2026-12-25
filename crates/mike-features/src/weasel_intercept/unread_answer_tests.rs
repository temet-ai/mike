use std::time::Duration;

use bytes::Bytes;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use super::{ForwarderCtx, run_gated_forwarder};
use crate::state::AppState;
use crate::store::models::RequestId;

const SOON: Duration = Duration::from_secs(2);

const OPENING: &str = concat!(
    "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\"}}\n\n",
    "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
);

const LISTED_PHRASE: &str = "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"It failed because of a pre-existing table.\"}}\n\n";

struct OpenAnswer {
    url: String,
    asked: oneshot::Receiver<()>,
    closed_by_mike: JoinHandle<std::io::Result<()>>,
}

async fn read_request(socket: &mut TcpStream) -> std::io::Result<()> {
    let mut seen = Vec::new();
    while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
        if socket.read_buf(&mut seen).await? == 0 {
            break;
        }
    }
    Ok(())
}

async fn until_closed(socket: &mut TcpStream) {
    let mut rest = [0_u8; 1024];
    while matches!(socket.read(&mut rest).await, Ok(n) if n > 0) {}
}

async fn answer_that_never_ends(sent: Option<String>) -> anyhow::Result<OpenAnswer> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}/v1/messages", listener.local_addr()?);
    let (asked_tx, asked) = oneshot::channel();
    let closed_by_mike = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await?;
        read_request(&mut socket).await?;
        let _ = asked_tx.send(());
        if let Some(sent) = sent {
            let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n";
            socket.write_all(format!("{head}{sent}").as_bytes()).await?;
        }
        until_closed(&mut socket).await;
        Ok(())
    });
    Ok(OpenAnswer {
        url,
        asked,
        closed_by_mike,
    })
}

struct Relay {
    state: AppState,
    client: mpsc::Receiver<Result<Bytes, std::io::Error>>,
    captured: mpsc::Receiver<Bytes>,
}

async fn relay(first: &OpenAnswer, correction_url: &str) -> anyhow::Result<Relay> {
    let state = AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await?;
    let upstream = reqwest::Client::new().post(&first.url).send().await?;
    let (parser_tx, captured) = mpsc::channel(64);
    let (body_tx, client) = mpsc::channel(64);
    state.tracker.spawn(run_gated_forwarder(
        upstream,
        parser_tx,
        body_tx,
        ForwarderCtx {
            state: state.clone(),
            upstream_url: correction_url.to_owned(),
            forward_headers: reqwest::header::HeaderMap::new(),
            original_body: Bytes::from_static(
                br#"{"messages":[{"role":"user","content":"Why did it fail?"}]}"#,
            ),
            forbidden_words: vec!["pre-existing".to_owned()],
            correction_prompt: "Go on without {word}.".to_owned(),
            original_request_id: RequestId::from_raw(1),
            session_id: "s".to_owned(),
        },
    ));
    Ok(Relay {
        state,
        client,
        captured,
    })
}

async fn read_until(
    client: &mut mpsc::Receiver<Result<Bytes, std::io::Error>>,
    wanted: &str,
) -> anyhow::Result<()> {
    let mut read = String::new();
    while !read.contains(wanted) {
        let chunk = tokio::time::timeout(SOON, client.recv())
            .await?
            .ok_or_else(|| anyhow::anyhow!("the reply ended after {read:?}"))??;
        read.push_str(std::str::from_utf8(&chunk)?);
    }
    Ok(())
}

#[tokio::test]
async fn unread_answer_reader_leaves_closes_the_upstream_and_keeps_what_arrived()
-> anyhow::Result<()> {
    let first = answer_that_never_ends(Some(OPENING.to_owned())).await?;
    let mut relay = relay(&first, "").await?;
    read_until(&mut relay.client, "content_block_start").await?;

    drop(relay.client);

    tokio::time::timeout(SOON, first.closed_by_mike).await???;
    let mut kept = Vec::new();
    while let Some(chunk) = tokio::time::timeout(SOON, relay.captured.recv()).await? {
        kept.extend_from_slice(&chunk);
    }
    assert_eq!(String::from_utf8(kept)?, OPENING);
    Ok(())
}

#[tokio::test]
async fn unread_answer_stop_with_a_reader_goes_on() -> anyhow::Result<()> {
    let first = answer_that_never_ends(Some(OPENING.to_owned())).await?;
    let mut relay = relay(&first, "").await?;
    read_until(&mut relay.client, "content_block_start").await?;

    relay.state.shutdown().cancel();

    let ended = tokio::time::timeout(Duration::from_millis(300), first.closed_by_mike).await;
    assert!(ended.is_err(), "an answer somebody reads must stay open");
    assert!(!relay.captured.is_closed());
    Ok(())
}

#[tokio::test]
async fn unread_answer_stop_closes_the_rest_of_a_cut_answer_not_its_correction()
-> anyhow::Result<()> {
    let first = answer_that_never_ends(Some(format!("{OPENING}{LISTED_PHRASE}"))).await?;
    let correction = answer_that_never_ends(Some(OPENING.to_owned())).await?;
    let mut relay = relay(&first, &correction.url).await?;
    read_until(&mut relay.client, "content_block_stop").await?;
    tokio::time::timeout(SOON, correction.asked).await??;
    assert!(!first.closed_by_mike.is_finished());

    relay.state.shutdown().cancel();

    tokio::time::timeout(SOON, first.closed_by_mike).await???;
    let ended = tokio::time::timeout(Duration::from_millis(300), correction.closed_by_mike).await;
    assert!(ended.is_err(), "the reader still waits for the correction");
    Ok(())
}

#[tokio::test]
async fn unread_answer_reader_leaves_during_the_correction_ends_every_task() -> anyhow::Result<()> {
    for correction_has_begun in [true, false] {
        let first = answer_that_never_ends(Some(format!("{OPENING}{LISTED_PHRASE}"))).await?;
        let sent = correction_has_begun.then(|| OPENING.to_owned());
        let correction = answer_that_never_ends(sent).await?;
        let mut relay = relay(&first, &correction.url).await?;
        read_until(&mut relay.client, "content_block_stop").await?;
        tokio::time::timeout(SOON, correction.asked).await??;
        if correction_has_begun {
            read_until(&mut relay.client, "\"index\":1").await?;
        }

        relay.state.shutdown().cancel();
        drop(relay.client);

        tokio::time::timeout(SOON, first.closed_by_mike).await???;
        tokio::time::timeout(SOON, correction.closed_by_mike).await???;
        relay.state.tracker.close();
        tokio::time::timeout(SOON, relay.state.tracker.wait()).await?;
        let store = relay.state.store.read().await;
        let requests = store.recent(10);
        assert_eq!(requests.len(), 1, "the correction is a request of its own");
        assert!(
            requests.iter().all(|request| request.status.is_terminal()),
            "correction begun: {correction_has_begun}"
        );
    }
    Ok(())
}
