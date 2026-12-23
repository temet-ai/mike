use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::Context as _;

fn pair(home: &Path, args: &[&str]) -> anyhow::Result<(String, String)> {
    let output = Command::new(crate::mike_program::mike_program()?)
        .env_clear()
        .env("HOME", home)
        .env("PATH", home.join("bin"))
        .env("XDG_STATE_HOME", home.join("state"))
        .current_dir(home)
        .args(["wright", "pair"])
        .args(args)
        .output()?;
    let token = std::fs::read_to_string(home.join("state/mike/operator-token"))
        .with_context(|| String::from_utf8_lossy(&output.stderr).into_owned())?;
    let written = [output.stdout, output.stderr].concat();
    Ok((
        String::from_utf8_lossy(&written).into_owned(),
        token.trim().to_owned(),
    ))
}

fn browser_that_notes_its_address(home: &Path) -> anyhow::Result<()> {
    let bin = home.join("bin");
    std::fs::create_dir(&bin)?;
    let noted = home.join("opened");
    for name in ["open", "xdg-open"] {
        let program = bin.join(name);
        std::fs::write(
            &program,
            format!("#!/bin/sh\nprintf '%s\\n' \"$1\" > '{}'\n", noted.display()),
        )?;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn opened_address(home: &Path) -> anyhow::Result<String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match std::fs::read_to_string(home.join("opened")) {
            Ok(address) if address.ends_with('\n') => return Ok(address.trim().to_owned()),
            _ if Instant::now() > deadline => anyhow::bail!("no browser was opened"),
            _ => std::thread::sleep(Duration::from_millis(5)),
        }
    }
}

#[test]
fn wright_pair_without_a_browser_writes_no_token_to_its_output() -> anyhow::Result<()> {
    let home = tempfile::tempdir()?;
    let (written, token) = pair(home.path(), &[])?;
    assert!(token.len() >= 32);
    assert!(!written.contains(&token));
    Ok(())
}

#[test]
fn wright_pair_with_open_gives_the_token_to_the_browser_alone() -> anyhow::Result<()> {
    let home = tempfile::tempdir()?;
    browser_that_notes_its_address(home.path())?;
    let (written, token) = pair(home.path(), &["--open"])?;
    assert!(written.contains("is opening in your browser"));
    assert!(!written.contains(&token));
    assert!(opened_address(home.path())?.ends_with(&format!("#pair={token}")));
    Ok(())
}
