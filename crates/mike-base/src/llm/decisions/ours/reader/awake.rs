use std::net::SocketAddr;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::time::{Instant, sleep};

const EVERY: Duration = Duration::from_millis(100);
const NOBODY_CALLS: Duration = Duration::from_secs(600);
const DISCARD: u16 = 9;

struct Way {
    host: String,
    called: Instant,
}

static WAY: Mutex<Option<Way>> = Mutex::new(None);
pub(super) fn called(host: &str) {
    let mut way = WAY.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    if let Some(way) = way.as_mut() {
        way.called = now;
        if way.host != host {
            host.clone_into(&mut way.host);
        }
        return;
    }
    *way = Some(Way {
        host: host.to_owned(),
        called: now,
    });
    drop(way);
    tokio::spawn(keep(DISCARD));
}
fn next() -> Option<String> {
    let mut way = WAY.lock().unwrap_or_else(PoisonError::into_inner);
    way.take_if(|way| way.called.elapsed() > NOBODY_CALLS);
    way.as_ref().map(|way| way.host.clone())
}

async fn keep(port: u16) {
    let out = UdpSocket::bind(SocketAddr::from(([0, 0, 0, 0], 0)))
        .await
        .ok();
    while let Some(host) = next() {
        if let Some(out) = &out {
            out.send_to(&[0], (host.as_str(), port)).await.ok();
        }
        sleep(EVERY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::{advance, timeout};

    #[tokio::test]
    async fn bytes_go_out_while_calls_come_and_stop_when_nobody_calls() -> anyhow::Result<()> {
        let there = UdpSocket::bind("127.0.0.1:0").await?;
        let port = there.local_addr()?.port();
        *WAY.lock().unwrap_or_else(PoisonError::into_inner) = Some(Way {
            host: "127.0.0.1".to_owned(),
            called: Instant::now(),
        });
        let kept = tokio::spawn(keep(port));
        let mut byte = [9; 2];
        for _ in 0..2 {
            let got = timeout(Duration::from_secs(5), there.recv(&mut byte)).await??;
            assert_eq!(got, 1);
        }
        tokio::time::pause();
        advance(NOBODY_CALLS + EVERY).await;
        timeout(Duration::from_secs(5), kept).await??;
        assert!(next().is_none());
        Ok(())
    }
}
