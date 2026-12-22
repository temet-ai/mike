use std::ffi::OsString;

use mike::store::persistence::migrations::source;

use super::{list_requested, listing};

fn args(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

#[test]
fn list_flag_is_accepted_only_alone() {
    assert!(list_requested(&args(&["--list-embedded-migrations"])));
    assert!(!list_requested(&args(&[])));
    assert!(!list_requested(&args(&[
        "--list-embedded-migrations",
        "serve"
    ])));
    assert!(!list_requested(&args(&[
        "serve",
        "--list-embedded-migrations"
    ])));
}

#[tokio::test]
async fn listing_names_every_migration_file_by_version() -> anyhow::Result<()> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(source::folder()?)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        let Some((version, _)) = name.split_once('_') else {
            anyhow::bail!("migration file {name} has no version prefix");
        };
        files.push(version.to_owned());
    }
    files.sort();
    let text = listing("0123456789abcdef", &source::read().await?);
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some("# digest 0123456789abcdef"));
    let mut listed: Vec<String> = lines.map(str::to_owned).collect();
    listed.sort();
    assert_eq!(listed, files);
    Ok(())
}
