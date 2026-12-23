use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, ensure};
use http_body_util::BodyExt;
use hyper::body::Incoming;
use rustls_pki_types::CertificateDer;
use rustls_pki_types::pem::PemObject;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpStream;
use tokio::process::{Child, ChildStderr, Command};
use tokio::sync::Semaphore;

use crate::common::{
    StubHandle, connect, install_crypto, paced_sse_stub, plain_http_stub, sse_frame, stream,
};
use crate::harness::{INTERCEPT_HOST, named_temp_dir};

const EVENTS: &str = "/v1/code/sessions/cse_test/worker/events/stream";
const LISTENS_WITHIN: Duration = Duration::from_secs(10);
const REFUSES_WITHIN: Duration = Duration::from_secs(3);
const PROBES_WITHIN: Duration = Duration::from_secs(3);
const STOPS_BEFORE_THE_GRACE_ENDS: Duration = Duration::from_secs(3);

struct Sidecar {
    process: Child,
    addr: SocketAddr,
    ca: CertificateDer<'static>,
    health: StubHandle,
}

fn sidecar_program() -> Result<OsString> {
    [
        "NEXTEST_BIN_EXE_proxy-forward",
        "CARGO_BIN_EXE_proxy-forward",
    ]
    .into_iter()
    .find_map(std::env::var_os)
    .context("the test runner names no proxy-forward program")
}

async fn start_sidecar(upstream: &StubHandle, dir: &Path) -> Result<Sidecar> {
    install_crypto();
    let health = plain_http_stub("{\"status\":\"ok\"}").await?;
    let mut process = Command::new(sidecar_program()?)
        .args(["serve", "--bind", "127.0.0.1:0"])
        .arg("--upstream")
        .arg(format!("http://{}", upstream.addr))
        .arg("--health-url")
        .arg(format!("http://{}/api/health", health.addr))
        .arg("--ca-dir")
        .arg(dir)
        .env("MIKE_FORWARD_PROBE_INTERVAL", "50ms")
        .env("NO_COLOR", "1")
        .env("RUST_LOG", "info")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("start the sidecar binary")?;
    let log = process.stderr.take().context("sidecar log")?;
    let addr = tokio::time::timeout(LISTENS_WITHIN, address_in(log)).await??;
    let ca = CertificateDer::from_pem_file(dir.join("ca-cert.pem"))
        .map_err(|e| anyhow!("read the sidecar's CA: {e}"))?;
    Ok(Sidecar {
        process,
        addr,
        ca,
        health,
    })
}

async fn address_in(log: ChildStderr) -> Result<SocketAddr> {
    let mut lines = BufReader::new(log).lines();
    while let Some(line) = lines.next_line().await? {
        if let Some(addr) = listening_on(&line) {
            tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
            return Ok(addr);
        }
    }
    Err(anyhow!("the sidecar ended before it listened"))
}

fn listening_on(line: &str) -> Option<SocketAddr> {
    line.contains("proxy-forward listening")
        .then(|| {
            line.split_whitespace()
                .find_map(|w| w.strip_prefix("bind="))
        })??
        .parse()
        .ok()
}

async fn sse_stub_let_through_by(gate: &Arc<Semaphore>, events: usize) -> Result<StubHandle> {
    let gate = Arc::clone(gate);
    paced_sse_stub(events, move || {
        let gate = Arc::clone(&gate);
        async move {
            if let Ok(permit) = gate.acquire().await {
                permit.forget();
            }
        }
    })
    .await
}

async fn next_text(answer: &mut http::Response<Incoming>) -> Result<Option<String>> {
    let Some(frame) = answer.body_mut().frame().await else {
        return Ok(None);
    };
    let data = frame
        .context("the answer was cut")?
        .into_data()
        .map_err(|_| anyhow!("trailers in an event stream"))?;
    Ok(Some(String::from_utf8(data.to_vec())?))
}

async fn send_sigterm(sidecar: &Sidecar) -> Result<()> {
    let pid = sidecar.process.id().context("the sidecar has a pid")?;
    let sent = Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .status()
        .await?;
    ensure!(sent.success(), "SIGTERM was not sent");
    Ok(())
}

async fn refuses_connections(addr: SocketAddr) -> Result<()> {
    let refused = async {
        while TcpStream::connect(addr).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(REFUSES_WITHIN, refused)
        .await
        .context("the sidecar still takes connections")
}

async fn probed_again(health: &StubHandle) -> Result<()> {
    let before = health.received.lock().await.len();
    let probed = async {
        while health.received.lock().await.len() == before {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(PROBES_WITHIN, probed)
        .await
        .context("the sidecar no longer looks whether mike is back")
}

async fn stopped(sidecar: &mut Sidecar) -> Result<ExitStatus> {
    tokio::time::timeout(STOPS_BEFORE_THE_GRACE_ENDS, sidecar.process.wait())
        .await
        .context("the sidecar waits for a connection that has nothing to finish")?
        .context("wait for the sidecar")
}

#[tokio::test]
async fn sigterm_during_an_answer_lets_it_finish_before_the_sidecar_exits() -> Result<()> {
    let events = 4;
    let gate = Arc::new(Semaphore::new(1));
    let upstream = sse_stub_let_through_by(&gate, events).await?;
    let dir = named_temp_dir("stop-answer")?;
    let mut sidecar = start_sidecar(&upstream, dir.path()).await?;
    let mut connection = connect(sidecar.addr, INTERCEPT_HOST, &sidecar.ca).await?;
    let mut answer = stream(&mut connection, INTERCEPT_HOST, EVENTS).await?;
    let mut received = next_text(&mut answer).await?.context("a first event")?;

    send_sigterm(&sidecar).await?;
    refuses_connections(sidecar.addr).await?;
    gate.add_permits(events - 1);
    while let Some(text) = next_text(&mut answer).await? {
        received.push_str(&text);
    }

    assert_eq!(received, (1..=events).map(sse_frame).collect::<String>());
    assert!(stopped(&mut sidecar).await?.success());
    drop(connection);
    Ok(())
}

#[tokio::test]
async fn sigterm_with_only_idle_connections_exits_before_the_grace_ends() -> Result<()> {
    let gate = Arc::new(Semaphore::new(1));
    let upstream = sse_stub_let_through_by(&gate, 1).await?;
    let dir = named_temp_dir("stop-idle")?;
    let mut sidecar = start_sidecar(&upstream, dir.path()).await?;
    let mut answered = connect(sidecar.addr, INTERCEPT_HOST, &sidecar.ca).await?;
    let mut answer = stream(&mut answered, INTERCEPT_HOST, EVENTS).await?;
    while next_text(&mut answer).await?.is_some() {}
    let silent = TcpStream::connect(sidecar.addr).await?;

    send_sigterm(&sidecar).await?;

    assert!(stopped(&mut sidecar).await?.success());
    drop((answered, silent));
    Ok(())
}

#[tokio::test]
async fn sigterm_during_an_answer_keeps_probing_mike_until_it_ends() -> Result<()> {
    let gate = Arc::new(Semaphore::new(1));
    let upstream = sse_stub_let_through_by(&gate, 2).await?;
    let dir = named_temp_dir("stop-probe")?;
    let sidecar = start_sidecar(&upstream, dir.path()).await?;
    let mut connection = connect(sidecar.addr, INTERCEPT_HOST, &sidecar.ca).await?;
    let mut answer = stream(&mut connection, INTERCEPT_HOST, EVENTS).await?;
    next_text(&mut answer).await?.context("a first event")?;

    send_sigterm(&sidecar).await?;
    refuses_connections(sidecar.addr).await?;

    probed_again(&sidecar.health).await
}
