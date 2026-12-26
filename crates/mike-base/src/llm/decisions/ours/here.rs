use std::net::{IpAddr, UdpSocket};

use crate::analysis::embeddings::egress::{is_loopback_url, url_host};

fn belongs_to_this_machine(address: IpAddr) -> bool {
    address.is_loopback() || UdpSocket::bind((address, 0)).is_ok()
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
    let addresses: Vec<IpAddr> = addresses.map(|address| address.ip()).collect();
    !addresses.is_empty() && addresses.into_iter().all(belongs_to_this_machine)
}

#[cfg(test)]
mod tests {
    use super::*;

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
