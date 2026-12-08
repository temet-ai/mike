#[path = "tree_guard/attrs.rs"]
mod attrs;
#[path = "tree_guard/listing.rs"]
mod listing;
#[path = "tree_guard/modules.rs"]
mod modules;
#[path = "tree_guard/rules.rs"]
mod rules;
#[path = "tree_guard/scan.rs"]
mod scan;
#[path = "tree_guard/sql.rs"]
mod sql;
#[path = "tree_guard/walk.rs"]
mod walk;

use std::path::Path;

use anyhow::{Result, bail, ensure};

use listing::{HostLabel, Listing};
use rules::Violation;

fn manifest_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn guard(path: &str, src: &str, listing: &Listing) -> Result<Vec<Violation>> {
    let scans = vec![scan::scan_source(path, src)?];
    rules::check(&scans, &[], listing)
}

fn host_label_listing(file: &str, function: &str) -> Listing {
    Listing {
        rehome: Vec::new(),
        host_label: vec![HostLabel {
            file: file.to_owned(),
            function: function.to_owned(),
            reason: "a display label".to_owned(),
        }],
    }
}

const HOST_READ: &str = r#"
fn label_host() -> String {
    std::process::Command::new("hostname")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}
"#;

#[test]
fn session_tree_and_hostname_rules_hold() -> Result<()> {
    let root = manifest_dir().join("../..");
    let tree = walk::load(&root)?;
    let listing = Listing::load(&manifest_dir().join("tests/tree_guard.toml"))?;
    let scans = tree
        .rust
        .iter()
        .map(|file| scan::scan_source(&file.path, &file.text))
        .collect::<Result<Vec<_>>>()?;
    let found = rules::check(&scans, &tree.sql, &listing)?;
    if found.is_empty() {
        return Ok(());
    }
    let lines: Vec<String> = found.iter().map(ToString::to_string).collect();
    bail!(
        "{} session-tree or hostname violations:\n{}",
        lines.len(),
        lines.join("\n")
    )
}

#[test]
fn guard_flags_session_insert_after_inline_test_module() -> Result<()> {
    let src = r#"
#[cfg(test)]
mod t;

fn admit_elsewhere(id: i64) {
    let _ = sqlx::query!("INSERT INTO sessions.sessions (id) VALUES ($1)", id);
}
"#;
    let found = guard("crates/mike-x/src/store.rs", src, &Listing::default())?;
    ensure!(
        found
            .iter()
            .any(|v| v.rule == 1 && v.func == "admit_elsewhere"),
        "the insert after an inline test module was not flagged: {found:?}"
    );
    Ok(())
}

#[test]
fn guard_skips_cfg_test_module_body() -> Result<()> {
    let src = r#"
#[cfg(test)]
mod t {
    fn seed() {
        let _ = "INSERT INTO sessions.sessions (id) VALUES (1)";
    }
}
"#;
    let found = guard("crates/mike-x/src/store.rs", src, &Listing::default())?;
    ensure!(
        found.is_empty(),
        "a cfg(test) module body was flagged: {found:?}"
    );
    Ok(())
}

#[test]
fn guard_permits_listed_host_label() -> Result<()> {
    let file = "crates/mike-x/src/label.rs";
    let found = guard(file, HOST_READ, &host_label_listing(file, "label_host"))?;
    ensure!(
        found.is_empty(),
        "a listed host label was flagged: {found:?}"
    );
    Ok(())
}

#[test]
fn guard_flags_hostname_read_outside_identity() -> Result<()> {
    let found = guard("crates/mike-x/src/other.rs", HOST_READ, &Listing::default())?;
    ensure!(
        found.iter().any(|v| v.rule == 4 && v.func == "label_host"),
        "a hostname read outside machine identity was not flagged: {found:?}"
    );
    Ok(())
}
