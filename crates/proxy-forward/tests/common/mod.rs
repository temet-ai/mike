#![allow(dead_code)]

mod certs;
mod client;
mod codex_client;
mod mock_upstream;

pub use certs::{install_crypto, mint_cert};
pub use client::{
    SESSION_ORIGIN, connect, connect_and_request, connect_and_request_h2,
    connect_and_request_owned, connect_and_stream, connect_and_upgrade, stream,
};
pub use codex_client::{CodexClient, CodexRequest};
pub use mock_upstream::{
    StubHandle, accept_then_reset_stub, paced_sse_stub, plain_http_stub, plain_reply_stub,
    plain_sse_stub, sse_frame, stoppable_accept_stub, tcp_echo_stub, tls_http_stub,
    tls_upgrade_stub, wait_until_unbound,
};
