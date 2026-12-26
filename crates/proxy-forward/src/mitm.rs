use std::sync::Arc;
use std::time::Duration;

use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto;
use tokio_rustls::TlsAcceptor;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::error::ForwardError;
use crate::health::ProxyHealth;
use crate::route::DispatchCtx;
use crate::upstream::UpstreamClients;

#[derive(Clone)]
pub struct MitmContext {
    pub acceptor: TlsAcceptor,
    pub clients: UpstreamClients,
    pub health: ProxyHealth,
    pub upstream_authority: http::uri::Authority,
    pub intercept_host: Arc<str>,
    pub direct_target: Option<Arc<str>>,
    pub max_body_bytes: usize,
    pub tracker: TaskTracker,
    pub stopping: CancellationToken,
    pub(crate) cutover_grace: Duration,
}

impl MitmContext {
    pub(crate) fn dispatch_ctx(&self) -> DispatchCtx<'_> {
        DispatchCtx {
            health: &self.health,
            clients: &self.clients,
            upstream_authority: &self.upstream_authority,
            intercept_host: &self.intercept_host,
            direct_target: self.direct_target.as_deref(),
            max_body_bytes: self.max_body_bytes,
            tracker: &self.tracker,
            cutover_grace: self.cutover_grace,
        }
    }
}

pub async fn serve<S>(client: S, ctx: MitmContext) -> Result<(), ForwardError>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let stopping = ctx.stopping.clone();
    let Some(accepted) = stopping
        .run_until_cancelled(ctx.acceptor.accept(client))
        .await
    else {
        return Ok(());
    };
    let tls = accepted.map_err(|e| ForwardError::TlsAccept(e.to_string()))?;

    let service = service_fn(move |req| {
        let ctx = ctx.clone();
        async move {
            Ok::<_, std::convert::Infallible>(crate::route::dispatch(req, ctx.dispatch_ctx()).await)
        }
    });

    let io = TokioIo::new(tls);
    let builder = auto::Builder::new(TokioExecutor::new());
    let mut connection = std::pin::pin!(builder.serve_connection_with_upgrades(io, service));
    let served = tokio::select! {
        served = connection.as_mut() => served,
        () = stopping.cancelled() => {
            connection.as_mut().graceful_shutdown();
            connection.await
        }
    };
    if let Err(e) = served {
        tracing::debug!(error = %e, "MITM connection serve ended");
    }
    Ok(())
}
