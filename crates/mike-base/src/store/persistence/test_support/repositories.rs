use std::path::Path;

pub fn write_repository(at: &Path, origin: Option<&str>) -> std::io::Result<()> {
    let git = at.join(".git");
    std::fs::create_dir_all(git.join("objects"))?;
    std::fs::create_dir_all(git.join("refs"))?;
    std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n")?;
    let config = origin.map_or_else(String::new, |url| {
        format!("[remote \"origin\"]\n\turl = {url}\n")
    });
    std::fs::write(git.join("config"), config)
}
