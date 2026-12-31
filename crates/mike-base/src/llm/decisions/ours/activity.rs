use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::routes::Lane;
use crate::analysis::embeddings::egress::is_loopback_url;
use crate::settings::SettingsOverlay;

const ACTIVITY: &[u8; 8] = b"mike-v1A";
const WAITED: &[u8; 8] = b"mike-v1W";
const RENEW: Duration = Duration::from_millis(250);

struct Signal {
    out: UdpSocket,
    target: SocketAddr,
}

fn destination(url: &str, remote: bool) -> Option<SocketAddr> {
    let url = reqwest::Url::parse(url).ok()?;
    if url.scheme() != "http" {
        return None;
    }
    let ip = match url.host_str()? {
        "localhost" => IpAddr::V4(Ipv4Addr::LOCALHOST),
        host => host.trim_matches(['[', ']']).parse().ok()?,
    };
    let private = match ip {
        IpAddr::V4(ip) => ip.is_private(),
        IpAddr::V6(ip) => ip.is_unique_local(),
    };
    (ip.is_loopback() || (remote && private)).then_some(SocketAddr::new(ip, url.port()?))
}

impl Signal {
    fn open(url: &str, remote: bool) -> Option<Self> {
        let target = destination(url, remote)?;
        let source = match target {
            SocketAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            SocketAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        };
        let out = UdpSocket::bind(SocketAddr::new(source, 0)).ok()?;
        out.set_nonblocking(true).ok()?;
        Some(Self { out, target })
    }

    fn send(&self, kind: &[u8; 8]) {
        let Ok(time) = SystemTime::now().duration_since(UNIX_EPOCH) else {
            return;
        };
        let mut data = [0; 16];
        data[..8].copy_from_slice(kind);
        data[8..].copy_from_slice(&time.as_millis().to_be_bytes()[8..]);
        let _ = self.out.send_to(&data, self.target);
    }

    async fn during<F: Future>(self, call: F) -> F::Output {
        tokio::pin!(call);
        loop {
            self.send(WAITED);
            tokio::select! {
                biased;
                result = &mut call => return result,
                () = tokio::time::sleep(RENEW) => {}
            }
        }
    }
}

pub fn activity(overlay: &SettingsOverlay) {
    let url = overlay.decisions_local_url.trim().trim_end_matches('/');
    let remote = overlay.semantic_allow_remote_embedding;
    if !remote && !is_loopback_url(url) {
        return;
    }
    super::reader::activity(url);
    if let Some(signal) = Signal::open(url, remote) {
        signal.send(ACTIVITY);
    }
}

pub(super) async fn during<F: Future>(lane: Lane, url: &str, remote: bool, call: F) -> F::Output {
    if lane == Lane::Waited
        && let Some(signal) = Signal::open(url, remote)
    {
        return signal.during(call).await;
    }
    call.await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::pending;

    #[test]
    fn hints_only_go_to_permitted_local_model_addresses() {
        let remote = "http://192.168.1.5:11437";
        assert!(destination(remote, false).is_none());
        assert!(destination(remote, true).is_some());
        assert!(destination("http://[::1]:11437", false).is_some());
        for url in [
            "https://192.168.1.5:11437",
            "http://localhost",
            "http://example.org:11437",
            "http://192.0.2.1:11437",
            "invalid",
        ] {
            assert!(destination(url, true).is_none());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn admission_renews_until_cancellation_and_other_lanes_stay_silent() -> anyhow::Result<()>
    {
        let there = UdpSocket::bind("127.0.0.1:0")?;
        there.set_read_timeout(Some(Duration::from_secs(1)))?;
        let url = format!("http://{}", there.local_addr()?);
        let read = |kind: &[u8; 8]| -> anyhow::Result<()> {
            let mut data = [0; 17];
            there.set_nonblocking(false)?;
            assert_eq!(there.recv(&mut data)?, 16);
            there.set_nonblocking(true)?;
            assert_eq!(&data[..8], kind);
            let sent = u64::from_be_bytes(data[8..16].try_into()?);
            assert!(sent > 1_000_000_000_000);
            Ok(())
        };
        activity(&SettingsOverlay {
            decisions_local_url: url.clone(),
            ..SettingsOverlay::default()
        });
        read(b"mike-v1A")?;
        for lane in [Lane::Soon, Lane::Background] {
            assert_eq!(during(lane, &url, false, async { 7 }).await, 7);
        }
        let empty = || {
            there
                .recv(&mut [0; 17])
                .is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock)
        };
        assert!(empty());
        {
            let mut first = std::pin::pin!(during(Lane::Waited, &url, false, pending::<()>()));
            assert!(futures::poll!(&mut first).is_pending());
            read(b"mike-v1W")?;
            tokio::time::advance(RENEW).await;
            assert!(futures::poll!(&mut first).is_pending());
            read(b"mike-v1W")?;
        }
        tokio::time::advance(RENEW * 3).await;
        assert!(empty());
        Ok(())
    }
}
