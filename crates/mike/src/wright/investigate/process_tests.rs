use std::os::unix::process::CommandExt as _;
use std::process::{Child, Command, Stdio};

use super::process::{bwrap_alive, kill_tree};
use super::test_support::{BWRAP, bwrap_missing, until};

const SPAWNS: usize = 20;

fn sandbox() -> anyhow::Result<(Child, i32)> {
    let child = Command::new(BWRAP)
        .args(["--ro-bind", "/", "/", "--die-with-parent", "sleep", "30"])
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    let pid = i32::try_from(child.id())?;
    Ok((child, pid))
}

#[test]
fn bwrap_alive_right_after_the_spawn_is_true() -> anyhow::Result<()> {
    if let Some(reason) = bwrap_missing() {
        eprintln!("{reason}");
        return Ok(());
    }
    let mut called_gone = 0;
    for _ in 0..SPAWNS {
        let (mut child, pid) = sandbox()?;
        called_gone += usize::from(!bwrap_alive(pid));
        kill_tree(pid);
        child.wait()?;
    }
    assert_eq!(
        called_gone, 0,
        "of {SPAWNS} sandboxes that had just started, this many were called gone"
    );
    Ok(())
}

#[tokio::test]
async fn bwrap_alive_ended_but_not_yet_waited_for_is_false() -> anyhow::Result<()> {
    if let Some(reason) = bwrap_missing() {
        eprintln!("{reason}");
        return Ok(());
    }
    let (mut child, pid) = sandbox()?;
    kill_tree(pid);
    until("the ended sandbox was called gone", || !bwrap_alive(pid)).await?;
    child.wait()?;
    Ok(())
}

#[test]
fn bwrap_alive_another_program_is_false() -> anyhow::Result<()> {
    assert!(!bwrap_alive(i32::try_from(std::process::id())?));
    Ok(())
}
