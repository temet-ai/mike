pub mod engine;
pub mod error_response;
pub mod forward;
pub mod handler;
#[cfg(test)]
pub mod refused_mail_db_tests;
pub mod remote_control;
pub mod response;
pub mod responses_capture;
pub mod sessionless;
pub mod upstream;

fn chat_activity(in_force: &crate::mike_state::InForce, method: &axum::http::Method, path: &str) {
    if *method != axum::http::Method::POST
        || !matches!(path.rsplit('/').next(), Some("messages" | "responses"))
    {
        return;
    }
    let live = in_force.load();
    if live.toggles.decisions {
        crate::llm::decisions::ours::activity(&live.settings);
    }
}

#[cfg(test)]
mod activity_tests {
    use super::chat_activity;
    use crate::feature_toggles::FeatureToggles;
    use crate::mike_state::InForce;
    use crate::settings::SettingsOverlay;
    use axum::http::Method;
    use std::net::UdpSocket;

    #[tokio::test]
    async fn only_live_chat_posts_signal_an_enabled_model() -> anyhow::Result<()> {
        let there = UdpSocket::bind("127.0.0.1:0")?;
        there.set_nonblocking(true)?;
        let state = |decisions| -> anyhow::Result<InForce> {
            Ok(InForce::new(
                FeatureToggles {
                    decisions,
                    ..FeatureToggles::default()
                },
                SettingsOverlay {
                    decisions_local_url: format!("http://{}", there.local_addr()?),
                    ..SettingsOverlay::default()
                },
            ))
        };
        let live = state(true)?;
        chat_activity(&state(false)?, &Method::POST, "/v1/messages");
        chat_activity(&live, &Method::POST, "/v1/messages/count_tokens");
        chat_activity(&live, &Method::GET, "/codex/responses");
        let mut bytes = [0; 17];
        assert!(
            there
                .recv(&mut bytes)
                .is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock)
        );
        there.set_nonblocking(false)?;
        there.set_read_timeout(Some(std::time::Duration::from_secs(1)))?;
        for route in ["/v1/messages", "/codex/pid/22/v1/responses"] {
            chat_activity(&live, &Method::POST, route);
            assert_eq!(there.recv(&mut bytes)?, 16);
            assert_eq!(&bytes[..8], b"mike-v1A");
        }
        Ok(())
    }
}
