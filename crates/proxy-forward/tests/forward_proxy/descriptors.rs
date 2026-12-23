use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Context, Result};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpStream;

use crate::harness::named_temp_dir;

#[tokio::test]
async fn sidecar_out_of_descriptors_waits_before_it_accepts_again() -> Result<()> {
    let dir = named_temp_dir("descriptors")?;
    let program = [
        "NEXTEST_BIN_EXE_proxy-forward",
        "CARGO_BIN_EXE_proxy-forward",
    ]
    .into_iter()
    .find_map(std::env::var_os)
    .context("the test runner names no proxy-forward program")?;
    let mut sidecar = tokio::process::Command::new("sh")
        .args(["-c", "ulimit -n 40; exec \"$@\"", "sh"])
        .arg(program)
        .args(["serve", "--bind", "127.0.0.1:0"])
        .args(["--upstream", "http://127.0.0.1:1"])
        .args(["--health-url", "http://127.0.0.1:1/"])
        .arg("--ca-dir")
        .arg(dir.path())
        .env("NO_COLOR", "1")
        .env("RUST_LOG", "info")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let mut log = BufReader::new(sidecar.stderr.take().context("log")?).lines();
    let bind = loop {
        let line = log.next_line().await?.context("the sidecar ended")?;
        if line.contains("proxy-forward listening")
            && let Some((_, rest)) = line.split_once("bind=")
        {
            break rest
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_owned();
        }
    };
    let failed = Arc::new(AtomicUsize::new(0));
    let counted = failed.clone();
    tokio::spawn(async move {
        while let Ok(Some(_)) = log.next_line().await {
            counted.fetch_add(1, Ordering::SeqCst);
        }
    });

    let mut held = Vec::new();
    for _ in 0..60 {
        held.push(TcpStream::connect(&bind).await?);
    }
    tokio::time::sleep(Duration::from_secs(1)).await;

    let lines = failed.load(Ordering::SeqCst);
    assert!(lines < 50, "{lines} log lines in a second");
    Ok(())
}
