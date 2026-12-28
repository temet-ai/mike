use std::time::Duration;

use super::{HTTP, LocalModel, is_loopback_url};

const HEALTH: &str = "/health";

impl LocalModel {
    pub async fn has_loaded(&self, within: Duration) -> bool {
        if !self.may_leave && !is_loopback_url(&self.url) {
            return false;
        }
        let Some(http) = HTTP.as_ref() else {
            return false;
        };
        let url = format!("{}{HEALTH}", self.url.trim().trim_end_matches('/'));
        tokio::time::timeout(within, http.get(url).send())
            .await
            .is_ok_and(|reply| reply.is_ok_and(|reply| reply.status().is_success()))
    }
}

#[cfg(test)]
mod tests {
    use tokio::net::TcpListener;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::settings::SettingsOverlay;

    const SOON_ENOUGH: Duration = Duration::from_secs(10);

    fn model(url: String) -> LocalModel {
        LocalModel::of(&SettingsOverlay {
            decisions_local_url: url,
            ..SettingsOverlay::default()
        })
    }

    #[tokio::test]
    async fn has_loaded_is_true_only_once_the_server_says_it_is_healthy() {
        let server = MockServer::start().await;
        let model = model(server.uri());
        for (status, loaded) in [(200, true), (503, false), (404, false)] {
            let _probe = Mock::given(method("GET"))
                .and(path(HEALTH))
                .respond_with(ResponseTemplate::new(status))
                .expect(1)
                .mount_as_scoped(&server)
                .await;
            let said = model.has_loaded(SOON_ENOUGH).await;
            assert_eq!(said, loaded, "HTTP {status}");
        }
    }

    #[tokio::test]
    async fn has_loaded_gives_up_on_a_server_that_holds_the_connection() -> anyhow::Result<()> {
        let server = TcpListener::bind("127.0.0.1:0").await?;
        let model = model(format!("http://{}", server.local_addr()?));
        let probe = model.has_loaded(SOON_ENOUGH);
        tokio::pin!(probe);
        let holding = async {
            let (socket, _) = server.accept().await?;
            socket.readable().await?;
            Ok::<_, std::io::Error>(socket)
        };
        let _connection = tokio::select! {
            result = holding => result?,
            _ = &mut probe => anyhow::bail!("the probe ended before the request arrived"),
        };
        tokio::time::pause();
        tokio::time::advance(SOON_ENOUGH).await;
        assert!(!probe.await);
        Ok(())
    }

    #[tokio::test]
    async fn has_loaded_asks_no_other_machine_without_leave() {
        let elsewhere = model("http://omit.example:11437".to_owned());
        assert!(!elsewhere.has_loaded(SOON_ENOUGH).await);
    }
}
