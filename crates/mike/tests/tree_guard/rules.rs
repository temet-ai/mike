use std::collections::HashMap;
use std::fmt;

use anyhow::Result;

use crate::listing::Listing;
use crate::modules::TestOnly;
use crate::scan::{FileScan, Found};
use crate::sql::{Sql, normalise};
use crate::walk::{SourceFile, file_name};

const SESSION_TREE: &str = "crates/mike-base/src/store/persistence/session_tree/";
const ADMIT: &str = "crates/mike-base/src/store/persistence/session_tree/admit.rs";
const PROJECT_STATE: &str = "crates/mike-base/src/store/persistence/project_state/";
const MACHINE_STATE: &str = "crates/mike-base/src/machine_state/";
const MACHINE_IDENTITY: &str = "crates/mike-base/src/machine_identity.rs";
const MACHINE_IDENTITY_DIR: &str = "crates/mike-base/src/machine_identity/";
const REHOME_FILES: [&str; 3] = [
    "session_projects.rs",
    "project_merge.rs",
    "machine_merge.rs",
];
const SQL_FILE: &str = "(sql file)";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Violation {
    pub(crate) rule: u8,
    pub(crate) file: String,
    pub(crate) func: String,
    pub(crate) detail: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "rule {}: {} fn {}: {}",
            self.rule, self.file, self.func, self.detail
        )
    }
}

#[derive(Clone, Copy)]
struct Site<'a> {
    file: &'a str,
    func: &'a str,
    via: Option<&'a str>,
}

impl Site<'_> {
    fn detail(&self, what: &str) -> String {
        match self.via {
            Some(sql) => format!("{what} (in {sql})"),
            None => what.to_owned(),
        }
    }
}

struct Ctx<'a> {
    listing: &'a Listing,
    sql: Sql,
    used_rehome: Vec<bool>,
    used_label: Vec<bool>,
    out: Vec<Violation>,
}

pub(crate) fn check(
    scans: &[FileScan],
    sql_files: &[SourceFile],
    listing: &Listing,
) -> Result<Vec<Violation>> {
    let test_only = TestOnly::from_scans(scans);
    let live: Vec<&FileScan> = scans.iter().filter(|s| !test_only.contains(s)).collect();
    let mut ctx = Ctx {
        listing,
        sql: Sql::new()?,
        used_rehome: vec![false; listing.rehome.len()],
        used_label: vec![false; listing.host_label.len()],
        out: Vec::new(),
    };
    for scan in &live {
        ctx.rust_file(scan);
    }
    ctx.sql_files(&live, sql_files);
    ctx.unused();
    let mut out = ctx.out;
    out.sort();
    out.dedup();
    Ok(out)
}

impl Ctx<'_> {
    fn push(&mut self, rule: u8, site: Site<'_>, what: &str) {
        self.out.push(Violation {
            rule,
            file: site.file.to_owned(),
            func: site.func.to_owned(),
            detail: site.detail(what),
        });
    }

    fn rust_file(&mut self, scan: &FileScan) {
        for literal in &scan.literals {
            let site = Site {
                file: &scan.path,
                func: &literal.func,
                via: None,
            };
            self.sql_text(site, &normalise(&literal.text));
        }
        for read in &scan.host_reads {
            self.host_read(scan, read);
        }
        self.labels_reading_machines(scan);
    }

    fn sql_files(&mut self, live: &[&FileScan], sql_files: &[SourceFile]) {
        let mut referrers: HashMap<&str, Vec<(&str, &str)>> = HashMap::new();
        for scan in live {
            for found in &scan.sql_refs {
                referrers
                    .entry(found.text.as_str())
                    .or_default()
                    .push((scan.path.as_str(), found.func.as_str()));
            }
        }
        for file in sql_files {
            let text = normalise(&file.text);
            let sites: Vec<Site<'_>> = match referrers.get(file.path.as_str()) {
                Some(refs) => refs
                    .iter()
                    .map(|(rs, func)| Site {
                        file: rs,
                        func,
                        via: Some(&file.path),
                    })
                    .collect(),
                None => vec![Site {
                    file: &file.path,
                    func: SQL_FILE,
                    via: None,
                }],
            };
            for site in sites {
                self.sql_text(site, &text);
            }
        }
    }

    fn sql_text(&mut self, site: Site<'_>, sql: &str) {
        if self.sql.inserts_session(sql) && site.file != ADMIT {
            self.push(
                1,
                site,
                "inserts a sessions.sessions row outside session_tree/admit.rs",
            );
        }
        let columns = self.sql.updated_session_columns(sql);
        let sets = |name: &str| columns.iter().any(|c| c == name);
        let sets_machine = sets("machine_uuid");
        let sets_home = sets("location_uuid") || sets("project_id");
        if sets_machine && !machine_owner(site.file) {
            self.push(
                2,
                site,
                "sets sessions.sessions.machine_uuid outside session_tree/ and machine_merge.rs",
            );
        }
        if sets_home && !self.rehome_owner(site) {
            self.push(3, site, "re-homes a session (sets location_uuid or project_id) outside the owners and tree_guard.toml");
        }
        if self.sql.looks_up_machine_by_name(sql) && !site.file.starts_with(MACHINE_STATE) {
            self.push(
                5,
                site,
                "selects from projects.machines by name or host_name outside machine_state/",
            );
        }
    }

    fn rehome_owner(&mut self, site: Site<'_>) -> bool {
        if site.file.starts_with(SESSION_TREE)
            || site.file.starts_with(PROJECT_STATE)
            || REHOME_FILES.contains(&file_name(site.file))
        {
            return true;
        }
        let mut listed = false;
        for (index, entry) in self.listing.rehome.iter().enumerate() {
            if entry.file == site.file && entry.function == site.func {
                self.used_rehome[index] = true;
                listed = true;
            }
        }
        listed
    }

    fn host_read(&mut self, scan: &FileScan, read: &Found) {
        if identity_scope(&scan.path) {
            return;
        }
        let mut listed = false;
        for (index, entry) in self.listing.host_label.iter().enumerate() {
            if entry.file == scan.path && entry.function == read.func {
                self.used_label[index] = true;
                listed = true;
            }
        }
        if !listed {
            let site = Site {
                file: &scan.path,
                func: &read.func,
                via: None,
            };
            let what = format!(
                "reads the OS hostname ({}) outside machine_identity.rs and machine_state/",
                read.text
            );
            self.push(4, site, &what);
        }
    }

    fn labels_reading_machines(&mut self, scan: &FileScan) {
        let listing = self.listing;
        for entry in listing.host_label.iter().filter(|e| e.file == scan.path) {
            let reads_machines = scan
                .literals
                .iter()
                .any(|l| l.func == entry.function && l.text.contains("projects.machines"));
            if reads_machines {
                let site = Site {
                    file: &scan.path,
                    func: &entry.function,
                    via: None,
                };
                self.push(
                    4,
                    site,
                    "a listed host-label function also reads projects.machines",
                );
            }
        }
    }

    fn unused(&mut self) {
        let listing = self.listing;
        for (entry, used) in listing.rehome.iter().zip(self.used_rehome.clone()) {
            if !used {
                let site = Site {
                    file: &entry.file,
                    func: &entry.function,
                    via: None,
                };
                let what = format!(
                    "listed in tree_guard.toml as re-homing sessions (owner: {}) but no longer does; remove the entry",
                    entry.owner
                );
                self.push(6, site, &what);
            }
        }
        for (entry, used) in listing.host_label.iter().zip(self.used_label.clone()) {
            if !used {
                let site = Site {
                    file: &entry.file,
                    func: &entry.function,
                    via: None,
                };
                self.push(6, site, "listed in tree_guard.toml as a host label but reads no hostname; remove the entry");
            }
        }
    }
}

fn machine_owner(file: &str) -> bool {
    file.starts_with(SESSION_TREE) || file_name(file) == "machine_merge.rs"
}

fn identity_scope(file: &str) -> bool {
    file == MACHINE_IDENTITY
        || file.starts_with(MACHINE_IDENTITY_DIR)
        || file.starts_with(MACHINE_STATE)
}
