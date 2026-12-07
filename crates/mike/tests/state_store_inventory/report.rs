use std::fmt::Write;
use std::path::Path;

const TOML: &str = "crates/mike/tests/state_stores.toml";

#[derive(Default)]
pub struct Report {
    invalid: Vec<String>,
    not_found: Vec<String>,
    unlisted: Vec<String>,
    missing: Vec<String>,
    clears: Vec<String>,
    allowed: Vec<String>,
}

impl Report {
    pub fn invalid(&mut self, problem: String) {
        self.invalid.push(problem);
    }

    pub fn not_found(&mut self, problem: String) {
        self.not_found.push(problem);
    }

    pub fn unlisted(&mut self, problem: String) {
        self.unlisted.push(problem);
    }

    pub fn missing(&mut self, problem: String) {
        self.missing.push(problem);
    }

    pub fn clear(&mut self, site: String, clear_ok: Option<&str>) {
        match clear_ok {
            Some(why) => self.allowed.push(format!("{site}: clear_ok: {why}")),
            None => self.clears.push(site),
        }
    }

    pub fn finish(self, root: &Path) {
        let problems = self.invalid.len()
            + self.not_found.len()
            + self.unlisted.len()
            + self.missing.len()
            + self.clears.len();
        let mut text = format!(
            "state store inventory of {}: {problems} problems; whole clears: {} without clear_ok, {} with clear_ok\n",
            root.display(),
            self.clears.len(),
            self.allowed.len()
        );
        section(
            &mut text,
            &format!("invalid entries in {TOML}"),
            &self.invalid,
        );
        section(
            &mut text,
            &format!("listed in {TOML} but not in the source"),
            &self.not_found,
        );
        section(
            &mut text,
            &format!("stores in the source not listed in {TOML}"),
            &self.unlisted,
        );
        section(
            &mut text,
            &format!("stores #632 names that {TOML} lacks"),
            &self.missing,
        );
        section(
            &mut text,
            "whole clears of a store without a clear_ok reason (evict instead, or add the enclosing fn to the entry's clear_ok)",
            &self.clears,
        );
        section(&mut text, "whole clears allowed by clear_ok", &self.allowed);
        println!("{text}");
        assert!(problems == 0, "{text}");
    }
}

fn section(text: &mut String, title: &str, lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    let _ = writeln!(text, "\n{title} ({}):", lines.len());
    for line in lines {
        let _ = writeln!(text, "  {line}");
    }
}
