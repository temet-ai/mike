#![allow(
    clippy::expect_used,
    reason = "the scan's regexes and the toml are fixed inputs; a bad one must fail the test loudly"
)]

#[path = "state_store_inventory/cfg.rs"]
mod cfg;
#[path = "state_store_inventory/chain.rs"]
mod chain;
#[path = "state_store_inventory/clears.rs"]
mod clears;
#[path = "state_store_inventory/detect.rs"]
mod detect;
#[path = "state_store_inventory/lexer.rs"]
mod lexer;
#[path = "state_store_inventory/listing.rs"]
mod listing;
#[path = "state_store_inventory/report.rs"]
mod report;
#[path = "state_store_inventory/required.rs"]
mod required;
#[path = "state_store_inventory/tree.rs"]
mod tree;

use std::path::{Path, PathBuf};

use clears::{FileClears, Store, file_clears};
use detect::Decls;
use listing::Listing;
use report::Report;
use tree::SourceFile;

const ROOT_VAR: &str = "MIKE_INVENTORY_ROOT";

fn scanned_root() -> PathBuf {
    let named = std::env::var_os(ROOT_VAR).map(PathBuf::from);
    let own = || PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    named.unwrap_or_else(|| own().join("../.."))
}

#[test]
fn every_state_store_is_listed_and_none_is_cleared_whole() {
    let root = scanned_root();
    let files = tree::load(&root);
    let decls = detect::declarations(&files);
    let listing = Listing::load(Path::new("tests/state_stores.toml"));
    let mut report = Report::default();
    listing.check(&decls, &mut report);
    required::check(&listing, &mut report);
    for file in &files {
        whole_clears(file, &decls, &listing, &mut report);
    }
    report.finish(&root);
}

fn whole_clears(file: &SourceFile, decls: &Decls, listing: &Listing, report: &mut Report) {
    let mut stores: Vec<&str> = listing
        .store
        .iter()
        .filter(|entry| entry.file == file.rel)
        .map(|entry| entry.name.as_str())
        .collect();
    stores.extend(
        decls
            .detected
            .iter()
            .filter(|found| found.file == file.rel)
            .map(|found| found.name.as_str()),
    );
    if stores.is_empty() {
        return;
    }
    let found = file_clears(file);
    stale_clear_ok(file, &found, listing, report);
    for site in &found.sites {
        let hit = stores.iter().find(|name| {
            let store = Store::of(name);
            let in_impl = in_impl(decls, &file.rel, &store, site.line);
            found.clears(site, &store, in_impl)
        });
        let Some(name) = hit else {
            continue;
        };
        let entry = listing.covering(&file.rel, name);
        let kind = entry.map_or("unlisted", |entry| entry.kind.as_str());
        let function = found.enclosing(site.line);
        let allowed = entry.and_then(|entry| entry.allows(function));
        report.clear(
            format!(
                "{}:{} {name} ({kind}) in fn {}",
                file.rel,
                site.line + 1,
                function.unwrap_or("?")
            ),
            allowed.map(|allowed| allowed.reason.as_str()),
        );
    }
}

fn stale_clear_ok(file: &SourceFile, found: &FileClears, listing: &Listing, report: &mut Report) {
    for entry in listing.store.iter().filter(|entry| entry.file == file.rel) {
        for allowed in entry.clear_ok.iter().flatten() {
            if !found.has_function(&allowed.function) {
                report.invalid(format!(
                    "{} {}: clear_ok names fn {}, which the file does not have",
                    entry.file, entry.name, allowed.function
                ));
            }
        }
    }
}

fn in_impl(decls: &Decls, file: &str, store: &Store, line: usize) -> bool {
    let Store::Type(ty) = store else {
        return false;
    };
    decls
        .impls
        .iter()
        .any(|(at, name, start, end)| at == file && name == ty && (*start..=*end).contains(&line))
}
