use std::time::Duration;

use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use crate::{Config, ForwardError};

pub async fn run_with_listener(
    config: Config,
    listener: TcpListener,
    cancel: CancellationToken,
) -> Result<(), ForwardError> {
    crate::serve::run_with_listener_with_grace(config, listener, cancel, Duration::ZERO).await
}
