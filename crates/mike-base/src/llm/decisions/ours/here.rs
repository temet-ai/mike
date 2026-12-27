use std::net::{SocketAddr, UdpSocket};

use crate::analysis::embeddings::egress::{is_loopback_url, url_host};

fn all_here(
    addresses: impl Iterator<Item = SocketAddr>,
    mut can_bind: impl FnMut(SocketAddr) -> bool,
) -> bool {
    let mut addresses = addresses.peekable();
    addresses.peek().is_some() && addresses.all(|addr| addr.ip().is_loopback() || can_bind(addr))
}

pub async fn is_on_this_machine(url: &str) -> bool {
    if is_loopback_url(url) {
        return true;
    }
    let Some(host) = url_host(url) else {
        return false;
    };
    let Ok(addresses) = tokio::net::lookup_host((host.as_str(), 0)).await else {
        return false;
    };
    all_here(addresses, |addr| UdpSocket::bind(addr).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_link_addresses_keep_their_interface_and_every_route_must_be_local()
    -> anyhow::Result<()> {
        let local: SocketAddr = "[fe80::1%3]:0".parse()?;
        let other: SocketAddr = "[fe80::1%4]:0".parse()?;
        let can_bind = |address| address == local;
        assert!(all_here([local].into_iter(), can_bind));
        assert!(!all_here([local, other].into_iter(), can_bind));
        assert!(!all_here([].into_iter(), can_bind));
        Ok(())
    }

    #[tokio::test]
    async fn only_an_address_of_this_machine_is_here() {
        for here in [
            "http://127.0.0.1:11437",
            "http://localhost:1",
            "http://[::1]:80",
        ] {
            assert!(is_on_this_machine(here).await, "{here}");
        }
        for elsewhere in [
            "http://192.0.2.7:11437",
            "https://203.0.113.9",
            "http://[2001:db8::7]:80",
            "http://no-such-host.invalid",
            "not a url",
        ] {
            assert!(!is_on_this_machine(elsewhere).await, "{elsewhere}");
        }
    }
}
