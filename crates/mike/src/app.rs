use std::sync::Arc;

use axum::Router;
use axum::routing::any;

use crate::proxy::handler::proxy_handler;
use crate::state::AppState;

pub fn proxy_router(state: AppState) -> Router {
    let policy = crate::web_base::host_guard::LocalAccessPolicy::proxy(&state.config);
    Router::new()
        .route("/v1/{*rest}", any(proxy_handler))
        .route("/v2/{*rest}", any(proxy_handler))
        .merge(crate::proxy::responses_capture::router(&state))
        .layer(axum::middleware::from_fn_with_state(
            Arc::new(policy),
            crate::web_base::host_guard::guard,
        ))
        .with_state(state)
}

#[cfg(any(test, feature = "test-seams"))]
pub fn inspect_router(state: AppState) -> Router {
    crate::api::manifest::inspect_router(state)
}

pub fn inspect_router_on(state: AppState, addr: std::net::SocketAddr) -> Router {
    let policy = crate::web_base::host_guard::LocalAccessPolicy::inspect_on(&state.config, addr);
    crate::api::manifest::local_router(state, policy)
}

pub fn with_callers(
    app: Router,
) -> axum::extract::connect_info::IntoMakeServiceWithConnectInfo<Router, std::net::SocketAddr> {
    app.into_make_service_with_connect_info()
}

pub fn spa_router_on(state: AppState, addr: std::net::SocketAddr) -> Router {
    let policy = crate::web_base::host_guard::LocalAccessPolicy::spa_on(&state.config, addr);
    guarded_spa_router(state, policy)
}

pub fn spa_router(state: AppState) -> Router {
    let policy = crate::web_base::host_guard::LocalAccessPolicy::spa(&state.config);
    guarded_spa_router(state, policy)
}

fn guarded_spa_router(
    state: AppState,
    policy: crate::web_base::host_guard::LocalAccessPolicy,
) -> Router {
    crate::api::manifest::local_router(state, policy.clone())
        .merge(crate::spa::spa_router())
        .layer(axum::middleware::from_fn_with_state(
            Arc::new(policy),
            crate::web_base::host_guard::guard,
        ))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use tower::ServiceExt;

    use super::spa_router;
    use crate::config::ProxyConfig;

    #[tokio::test]
    async fn spa_router_api_health_returns_non_html() -> anyhow::Result<()> {
        let state = crate::state::AppState::new(ProxyConfig::for_tests_in_memory()).await?;
        let app = spa_router(state);
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/health")
                    .header(header::HOST, "127.0.0.1:9990")
                    .body(Body::empty())?,
            )
            .await?;
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string();
        assert!(
            content_type.starts_with("application/json"),
            "expected application/json content-type on /api/health, got {content_type:?}"
        );
        let body = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
        assert!(
            !body.starts_with(b"<!doctype"),
            "expected JSON body, got SPA fallback HTML: {:?}",
            String::from_utf8_lossy(&body)
        );
        Ok(())
    }

    #[tokio::test]
    async fn the_assistant_is_behind_the_same_checks_as_the_other_routes() -> anyhow::Result<()> {
        let state = crate::state::AppState::new(ProxyConfig::for_tests_in_memory()).await?;
        let app = spa_router(state);
        for (header, value, says) in [
            ("host", "evil.example", "host not allowed"),
            ("origin", "http://evil.example", "origin not allowed"),
            ("sec-fetch-site", "cross-site", "approved origin"),
            ("accept", "*/*", "only on the machine it runs on"),
        ] {
            let mut request = Request::builder()
                .uri("/api/assistant/health")
                .header(header::HOST, "127.0.0.1:9990")
                .body(Body::empty())?;
            request.headers_mut().insert(header, value.parse()?);
            let response = app.clone().oneshot(request).await?;
            assert_eq!(
                response.status(),
                StatusCode::FORBIDDEN,
                "{header}: {value}"
            );
            let body = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
            let said = String::from_utf8_lossy(&body);
            assert!(said.contains(says), "{header}: {value}: {said}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn spa_router_unmatched_api_path_returns_404_not_html() -> anyhow::Result<()> {
        let state = crate::state::AppState::new(ProxyConfig::for_tests_in_memory()).await?;
        let app = spa_router(state);
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/nonexistent-zzz")
                    .header(header::HOST, "127.0.0.1:9990")
                    .body(Body::empty())?,
            )
            .await?;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string();
        assert!(
            !content_type.starts_with("text/html"),
            "expected a non-HTML 404, got content-type {content_type:?}"
        );
        Ok(())
    }
}
