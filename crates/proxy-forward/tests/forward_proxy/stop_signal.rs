use std::net::SocketAddr;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, ensure};
use http_body_util::BodyExt;
use hyper::body::Incoming;
use rustls_pki_types::CertificateDer;
use rustls_pki_types::pem::PemObject;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

use crate::common::{
    StubHandle, connect_and_stream, install_crypto, plain_http_stub, plain_sse_stub, sse_frame,
};
use crate::harness::{INTERCEPT_HOST, named_temp_dir};

const EVENTS: &str = "/v1/code/sessions/cse_test/worker/events/stream";
const STOPS_WITHIN: Duration = Duration::from_secs(8);

struct Sidecar {
    process: Child,
    addr: SocketAddr,
}

async fn start_sidecar(upstream: &StubHandle, health: &StubHandle, ca: &Path) -> Result<Sidecar> {
    install_crypto();
    let mut process = Command::new(env!("CARGO_BIN_EXE_proxy-forward"))
        .args(["serve", "--bind", "127.0.0.1:0"])
        .arg("--upstream")
        .arg(format!("http://{}", upstream.addr))
        .arg("--health-url")
        .arg(format!("http://{}/api/health", health.addr))
        .arg("--ca-dir")
        .arg(ca)
        .env("NO_COLOR", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("start the sidecar binary")?;
    let mut log = BufReader::new(process.stderr.take().context("sidecar log")?).lines();
    let addr = loop {
        let line = log
            .next_line()
            .await?
            .ok_or_else(|| anyhow!("the sidecar ended before it listened"))?;
        if let Some(addr) = listening_on(&line) {
            break addr;
        }
    };
    tokio::spawn(async move { while let Ok(Some(_)) = log.next_line().await {} });
    Ok(Sidecar { process, addr })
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

async fn stopped(sidecar: &mut Sidecar) -> Result<ExitStatus> {
    Ok(tokio::time::timeout(STOPS_WITHIN, sidecar.process.wait()).await??)
}

#[tokio::test]
async fn sigterm_during_an_answer_lets_it_finish_before_the_sidecar_exits() -> Result<()> {
    let events = 4;
    let upstream = plain_sse_stub(events, Duration::from_millis(100)).await?;
    let health = plain_http_stub("{\"status\":\"ok\"}").await?;
    let dir = named_temp_dir("stop")?;
    let mut sidecar = start_sidecar(&upstream, &health, dir.path()).await?;
    let ca = CertificateDer::from_pem_file(dir.path().join("ca-cert.pem"))
        .map_err(|e| anyhow!("read the sidecar's CA: {e}"))?;
    let mut answer = connect_and_stream(sidecar.addr, INTERCEPT_HOST, &ca, EVENTS).await?;
    let mut received = next_text(&mut answer).await?.context("a first event")?;

    send_sigterm(&sidecar).await?;
    while let Some(text) = next_text(&mut answer).await? {
        received.push_str(&text);
    }
    drop(answer);

    assert_eq!(received, (1..=events).map(sse_frame).collect::<String>());
    assert!(stopped(&mut sidecar).await?.success());
    Ok(())
}
