use tokio::process::Command;

use super::SocketEnds;
use super::lsof::holder;

const LSOF: &str = "/usr/sbin/lsof";

pub(super) async fn find(ends: SocketEnds, _session_started_ms: Option<u64>) -> Option<i32> {
    let listed = Command::new(LSOF)
        .args(["-nP", "-sTCP:ESTABLISHED", "-Fpn"])
        .arg(format!("-iTCP@{}", ends.client))
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    holder(&String::from_utf8_lossy(&listed.stdout), ends)
}
