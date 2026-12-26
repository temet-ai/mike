pub const PRODUCT: &str = "mike";

#[cfg(any(test, feature = "test-seams"))]
const DEFAULT_INSPECT_PORT: u16 = 9989;

pub fn user_agent(component: &str) -> String {
    format!("{PRODUCT}/{} {component}", env!("CARGO_PKG_VERSION"))
}

pub fn builder(component: &str) -> reqwest::ClientBuilder {
    away_from_the_live_mike(reqwest::Client::builder().user_agent(user_agent(component)))
}

pub fn direct_builder(component: &str) -> reqwest::ClientBuilder {
    away_from_the_live_mike(
        reqwest::Client::builder()
            .user_agent(user_agent(component))
            .no_proxy(),
    )
}

#[cfg(not(any(test, feature = "test-seams")))]
fn away_from_the_live_mike(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    builder
}

#[cfg(any(test, feature = "test-seams"))]
fn away_from_the_live_mike(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    builder.proxy(reqwest::Proxy::custom(|url| {
        assert!(
            !is_default_inspect_address(url),
            "a test asked {url}, the default inspect address, where this machine's own mike answers. \
             Give the code under test the address of a stub: MIKE_INSPECT_URL, or the setting it \
             takes its address from."
        );
        None::<reqwest::Url>
    }))
}

#[cfg(any(test, feature = "test-seams"))]
fn is_default_inspect_address(url: &reqwest::Url) -> bool {
    url.port() == Some(DEFAULT_INSPECT_PORT)
        && matches!(
            url.host_str(),
            Some("127.0.0.1" | "localhost" | "[::1]" | "0.0.0.0")
        )
}

pub fn client(component: &str) -> reqwest::Client {
    builder(component).build().unwrap_or_else(|error| {
        tracing::warn!(%error, component, "http client: building failed, using one without a user agent");
        reqwest::Client::new()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_agent_names_mike_its_version_and_the_component() {
        let agent = user_agent("fleet-cli");
        assert!(agent.starts_with("mike/"), "{agent}");
        assert!(agent.ends_with(" fleet-cli"), "{agent}");
    }

    #[tokio::test]
    #[should_panic(expected = "a test asked http://127.0.0.1:9989")]
    async fn a_test_that_asks_the_default_inspect_address_fails() {
        let _ = client("live-mike")
            .get("http://127.0.0.1:9989/api/health")
            .send()
            .await;
    }

    #[tokio::test]
    #[should_panic(expected = "a test asked http://localhost:9989")]
    async fn a_direct_client_that_asks_the_default_inspect_address_fails_too() {
        let Ok(client) = direct_builder("live-mike").build() else {
            return;
        };
        let _ = client.get("http://localhost:9989/api/health").send().await;
    }

    #[test]
    fn only_this_machines_default_inspect_address_is_kept_from_tests() -> anyhow::Result<()> {
        for (url, refused) in [
            ("http://127.0.0.1:9989/api/health", true),
            ("http://[::1]:9989/", true),
            ("http://127.0.0.1:19989/", false),
            ("http://example.com:9989/", false),
            ("http://127.0.0.1/", false),
        ] {
            assert_eq!(is_default_inspect_address(&url.parse()?), refused, "{url}");
        }
        Ok(())
    }
}
