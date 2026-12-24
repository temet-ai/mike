use bytes::Bytes;
use futures::{Stream, StreamExt};
use tokio::sync::mpsc;

type ClientTx = mpsc::Sender<Result<Bytes, std::io::Error>>;

pub async fn next_while_read<S>(stream: &mut S, body_tx: &ClientTx) -> Option<S::Item>
where
    S: Stream + Unpin,
{
    while_read(stream.next(), body_tx).await.flatten()
}

pub async fn while_read<F: Future>(work: F, body_tx: &ClientTx) -> Option<F::Output> {
    tokio::select! {
        biased;
        () = body_tx.closed() => None,
        done = work => Some(done),
    }
}
