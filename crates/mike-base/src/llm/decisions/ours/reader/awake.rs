use std::net::SocketAddr;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::time::{Instant, sleep};

const EVERY: Duration = Duration::from_millis(100);
const BETWEEN_REHEARSALS: u32 = 20;
const NOBODY_CALLS: Duration = Duration::from_secs(600);
const NOBODY_CAME: Duration = Duration::from_secs(60);
const DISCARD: u16 = 9;

struct Way {
    host: String,
    until: Instant,
}

static WAY: Mutex<Option<Way>> = Mutex::new(None);
pub(super) fn called(host: &str) {
    keep_open(host, NOBODY_CALLS);
}
pub(super) fn expected(host: &str) {
    keep_open(host, NOBODY_CAME);
}

fn keep_open(host: &str, a_while: Duration) {
    let mut way = WAY.lock().unwrap_or_else(PoisonError::into_inner);
    let until = Instant::now() + a_while;
    if let Some(way) = way.as_mut() {
        if way.host == host {
            way.until = way.until.max(until);
        } else {
            host.clone_into(&mut way.host);
            way.until = until;
        }
        return;
    }
    *way = Some(Way {
        host: host.to_owned(),
        until,
    });
    drop(way);
    tokio::spawn(keep(DISCARD));
}

fn next() -> Option<String> {
    let mut way = WAY.lock().unwrap_or_else(PoisonError::into_inner);
    way.take_if(|way| Instant::now() > way.until);
    way.as_ref().map(|way| way.host.clone())
}

async fn keep(port: u16) {
    let out = UdpSocket::bind(SocketAddr::from(([0, 0, 0, 0], 0)))
        .await
        .ok();
    let mut rounds = 0_u32;
    while let Some(host) = next() {
        if let Some(out) = &out {
            out.send_to(&[0], (host.as_str(), port)).await.ok();
        }
        if rounds.is_multiple_of(BETWEEN_REHEARSALS) {
            tokio::task::spawn_blocking(super::keep_warm);
        }
        rounds = rounds.wrapping_add(1);
        sleep(EVERY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::{advance, timeout};

    #[tokio::test]
    async fn radio_packets_stop_after_the_hint_unless_a_real_call_extends_it() -> anyhow::Result<()>
    {
        let there = UdpSocket::bind("127.0.0.1:0").await?;
        let port = there.local_addr()?.port();
        *WAY.lock().unwrap_or_else(PoisonError::into_inner) = Some(Way {
            host: "127.0.0.1".to_owned(),
            until: Instant::now() + NOBODY_CAME,
        });
        let kept = tokio::spawn(keep(port));
        let mut byte = [9; 2];
        let limit = Duration::from_secs(5);
        assert_eq!(timeout(limit, there.recv(&mut byte)).await??, 1);
        tokio::time::pause();
        advance(EVERY + Duration::from_millis(1)).await;
        tokio::time::resume();
        assert_eq!(timeout(limit, there.recv(&mut byte)).await??, 1);
        tokio::time::pause();
        advance(NOBODY_CAME + EVERY).await;
        timeout(Duration::from_secs(5), kept).await??;
        assert!(next().is_none());

        *WAY.lock().unwrap_or_else(PoisonError::into_inner) = Some(Way {
            host: "127.0.0.1".to_owned(),
            until: Instant::now() + NOBODY_CAME,
        });
        called("127.0.0.1");
        expected("127.0.0.1");
        advance(NOBODY_CAME + EVERY).await;
        assert!(next().is_some());
        advance(NOBODY_CALLS - NOBODY_CAME).await;
        assert!(next().is_none());
        Ok(())
    }
}
