use std::net::{Ipv4Addr, SocketAddr};

const PORT_VARIABLE: &str = "PROMPT_ASSISTANT_PORT";
const DEFAULT_PORT: u16 = 9985;

pub fn address() -> SocketAddr {
    at(std::env::var(PORT_VARIABLE).ok().as_deref())
}

fn at(port: Option<&str>) -> SocketAddr {
    let port = port
        .and_then(|port| port.trim().parse().ok())
        .unwrap_or(DEFAULT_PORT);
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

#[cfg(test)]
mod tests {
    use super::at;

    #[test]
    fn the_port_is_the_one_named_or_else_the_default() {
        for (port, expected) in [
            (None, "127.0.0.1:9985"),
            (Some("9999"), "127.0.0.1:9999"),
            (Some(""), "127.0.0.1:9985"),
            (Some("evil.example:80"), "127.0.0.1:9985"),
        ] {
            assert_eq!(at(port).to_string(), expected, "{port:?}");
        }
    }
}
