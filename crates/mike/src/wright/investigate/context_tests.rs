use super::context::binary_copy;

#[test]
fn binary_copy_is_made_once_and_older_copies_are_removed() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let running = dir.path().join("running");
    std::fs::write(&running, b"\x7fELF new build")?;
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin)?;
    std::fs::write(bin.join("mike-1-2-3"), b"old build")?;
    let first = binary_copy(&running, &bin).map_err(anyhow::Error::msg)?;
    assert_eq!(std::fs::read(&first)?, std::fs::read(&running)?);
    let modified = std::fs::metadata(&first)?.modified()?;
    let second = binary_copy(&running, &bin).map_err(anyhow::Error::msg)?;
    assert_eq!(first, second);
    assert_eq!(std::fs::metadata(&second)?.modified()?, modified);
    assert!(!bin.join("mike-1-2-3").exists());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn binary_copy_still_works_after_the_running_file_is_deleted() -> anyhow::Result<()> {
    use std::io::{Read as _, Write as _};

    let dir = tempfile::tempdir()?;
    let original = dir.path().join("cat");
    std::fs::copy("/usr/bin/cat", &original)?;
    let mut child = std::process::Command::new(&original)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()?;
    let (Some(input), Some(output)) = (child.stdin.as_mut(), child.stdout.as_mut()) else {
        anyhow::bail!("the child has no pipes");
    };
    input.write_all(b"started\n")?;
    let mut echoed = [0u8; 8];
    output.read_exact(&mut echoed)?;
    std::fs::remove_file(&original)?;
    let live = format!("/proc/{}/exe", child.id());
    let made = binary_copy(std::path::Path::new(&live), &dir.path().join("bin"));
    child.kill()?;
    child.wait()?;
    let copy = made.map_err(anyhow::Error::msg)?;
    assert!(
        super::context::is_elf(&copy),
        "copy at {} must be an executable",
        copy.display()
    );
    Ok(())
}
