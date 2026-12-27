use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use super::features::Features;
use crate::launch::fleet::commit_note::parse_numstat;
use crate::launch::fleet::watch::git;
use crate::llm::decisions::Question;
use crate::llm::decisions::point::noul;

pub const QUESTION_SET: &str = "docs_agent_v1";
const DIFF_CHARS: usize = 6_000;
const NEEDS: &str = "Yes, the documentation category needs updating.";
const NEEDS_NOT: &str = "No, the documentation category is unaffected.";

static A_TEST: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(^|/)(tests?|stories)(/|\.|_)|_tests?\.rs$|\.(test|stories)\.").ok()
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub status: char,
    pub path: String,
}

pub fn changes(name_status: &str) -> Vec<Change> {
    name_status
        .lines()
        .filter_map(|line| {
            let (status, path) = line.split_once('\t')?;
            Some(Change {
                status: status.chars().next()?,
                path: path.to_owned(),
            })
        })
        .collect()
}

pub struct Category {
    pub name: &'static str,
    pub documents: &'static [&'static str],
    asks: &'static str,
    scope: fn(&str) -> bool,
    is_contract: fn(&str) -> bool,
    keeps_it: fn(&Change) -> bool,
}

fn is_test(one: &Change) -> bool {
    A_TEST.as_ref().is_some_and(|re| re.is_match(&one.path))
}

fn is_migration(path: &str) -> bool {
    path.rsplit_once("/migrations/")
        .is_some_and(|(_, file)| file.ends_with(".sql") && !file.contains('/'))
}

fn is_crate_contract(path: &str) -> bool {
    let Some((_, inside)) = path
        .strip_prefix("crates/")
        .and_then(|path| path.split_once('/'))
    else {
        return false;
    };
    inside == "Cargo.toml"
        || (inside.starts_with("src/") && inside.rsplit('/').next() == Some("part.rs"))
}

fn is_command(path: &str) -> bool {
    path.strip_prefix("scripts/").is_some_and(|name| {
        !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
    })
}

fn is_page(path: &str) -> bool {
    path.starts_with("frontend/src/routes/") && path.rsplit('/').next() == Some("+page.svelte")
}

pub static CATEGORIES: [Category; 4] = [
    Category {
        name: "architecture",
        documents: &[
            "docs/ARCHITECTURE.md",
            "docs/REQUEST_FLOW.md",
            "docs/STARTUP_FLOW.md",
        ],
        asks: "Does this change alter system design, port layout, data flows, component responsibilities, or MCP tool count or shape, so that the architecture documentation needs updating?",
        scope: |path| path.starts_with("crates/"),
        is_contract: is_crate_contract,
        keeps_it: is_test,
    },
    Category {
        name: "schema",
        documents: &["docs/SCHEMA.md"],
        asks: "Does this change add or alter a database migration or table definition, so that the schema documentation needs updating?",
        scope: is_migration,
        is_contract: is_migration,
        keeps_it: |_| false,
    },
    Category {
        name: "guides",
        documents: &[
            "docs/TROUBLESHOOTING.md",
            "docs/development/sqlx-prepare.md",
            "docs/development/mcp-from-monitor.md",
        ],
        asks: "Does this change alter scripts, the Makefile, cargo configuration or developer-workflow files, so that the developer guides need updating?",
        scope: |path| {
            path.starts_with("scripts/") || path == "Makefile" || path.starts_with(".cargo/")
        },
        is_contract: is_command,
        keeps_it: is_test,
    },
    Category {
        name: "ui_help",
        documents: &["docs/frontend/ROUTES.md"],
        asks: "Does this change add or remove a frontend route or page component, so that the UI help pages need updating?",
        scope: |path| path.starts_with("frontend/src/routes/"),
        is_contract: is_page,
        keeps_it: |one| one.status == 'M',
    },
];

impl Category {
    pub fn contract_stands(&self, changes: &[Change]) -> bool {
        let mut inside = changes
            .iter()
            .filter(|one| (self.scope)(&one.path))
            .peekable();
        inside.peek().is_some() && inside.all(self.keeps_it)
    }

    pub fn is_open(&self, changes: &[Change]) -> bool {
        let in_scope = changes.iter().any(|one| (self.scope)(&one.path));
        let is_settled = changes
            .iter()
            .any(|one| matches!(one.status, 'A' | 'D') && (self.is_contract)(&one.path));
        in_scope && !is_settled
    }
}

fn category(name: &str) -> Option<&'static Category> {
    CATEGORIES.iter().find(|category| category.name == name)
}

pub fn question(name: &str) -> Option<BTreeMap<String, Question>> {
    let asks = category(name)?.asks;
    Some(BTreeMap::from([(
        name.to_owned(),
        noul(asks, NEEDS, NEEDS_NOT),
    )]))
}

fn share(some: usize, of: usize) -> f64 {
    some as f64 / of.max(1) as f64
}

pub fn numbers(name: &str, changes: &[Change], lines: &BTreeMap<String, u64>) -> Option<Features> {
    let category = category(name)?;
    let code: Vec<&Change> = changes
        .iter()
        .filter(|one| !one.path.ends_with(".md"))
        .collect();
    let inside: Vec<&Change> = code
        .iter()
        .copied()
        .filter(|one| (category.scope)(&one.path))
        .collect();
    let size = |of: &[&Change]| -> usize {
        let lines = of.iter().filter_map(|one| lines.get(&one.path));
        usize::try_from(lines.sum::<u64>()).unwrap_or(usize::MAX)
    };
    let count = |is: &dyn Fn(&Change) -> bool| inside.iter().filter(|one| is(one)).count();
    let of_all = inside.len();
    Some(
        Features::default()
            .count("files", of_all)
            .count("lines", size(&inside))
            .number("share_of_change", share(size(&inside), size(&code)))
            .number("new_files", share(count(&|one| one.status == 'A'), of_all))
            .number(
                "removed_files",
                share(count(&|one| one.status == 'D'), of_all),
            )
            .number("test_files", share(count(&is_test), of_all))
            .number(
                "contract_files",
                share(count(&|one| (category.is_contract)(&one.path)), of_all),
            ),
    )
}

pub struct Facts {
    pub lines: BTreeMap<String, u64>,
    pub state: Value,
}

fn shared_out(diff: &str, limit: usize) -> String {
    let mut starts: Vec<usize> = diff
        .match_indices("\ndiff --git ")
        .map(|(at, _)| at + 1)
        .collect();
    starts.insert(0, 0);
    let ends = starts.iter().skip(1).copied().chain([diff.len()]);
    let parts: Vec<Vec<char>> = starts
        .iter()
        .zip(ends)
        .map(|(from, to)| diff[*from..to].chars().collect())
        .collect();
    let mut order: Vec<usize> = (0..parts.len()).collect();
    order.sort_by_key(|at| parts[*at].len());
    let mut kept = vec![0; parts.len()];
    let mut left = limit;
    for (done, at) in order.iter().enumerate() {
        kept[*at] = parts[*at].len().min(left / (parts.len() - done));
        left -= kept[*at];
    }
    parts
        .iter()
        .zip(kept)
        .flat_map(|(part, most)| part.iter().take(most))
        .collect()
}

pub async fn read(checkout: &str, sha: &str, changes: &[Change]) -> Option<Facts> {
    let parent = format!("{sha}~1");
    let run = async |args: &[&str]| -> Option<String> {
        let raw = git(checkout, args, None).await?;
        Some(String::from_utf8_lossy(&raw).into_owned())
    };
    let numstat = run(&["diff", "--numstat", "--no-renames", &parent, sha]).await?;
    let stat = run(&["diff", &parent, sha, "--stat"]).await?;
    let diff = run(&["diff", &parent, sha, "--unified=2"]).await?;
    let lines = parse_numstat(&numstat)
        .into_iter()
        .filter_map(|file| Some((file.path, file.added? + file.deleted?)))
        .collect();
    let files: Vec<&str> = changes.iter().map(|one| one.path.as_str()).collect();
    Some(Facts {
        lines,
        state: json!({
            "changed_files": files,
            "diff_summary": stat,
            "diff_head": shared_out(&diff, DIFF_CHARS),
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = include_str!("../../../../../../scripts/docs-agent/steps/analyze.py");
    const STEPS: [&str; 4] = [
        include_str!("../../../../../../scripts/docs-agent/steps/architecture.py"),
        include_str!("../../../../../../scripts/docs-agent/steps/schema.py"),
        include_str!("../../../../../../scripts/docs-agent/steps/guides.py"),
        include_str!("../../../../../../scripts/docs-agent/steps/ui_help.py"),
    ];

    fn one_line(script: &str) -> String {
        let joined: String = script.split('"').collect();
        joined.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn changed(status: char, path: &str) -> Change {
        Change {
            status,
            path: path.to_owned(),
        }
    }

    #[test]
    fn the_questions_and_documents_are_those_of_the_script() {
        let script = one_line(SCRIPT);
        for (category, step) in CATEGORIES.iter().zip(STEPS) {
            assert!(script.contains(category.asks), "{}", category.name);
            for document in category.documents {
                assert!(step.contains(document), "{document}");
            }
        }
        assert!(script.contains(NEEDS) && script.contains(NEEDS_NOT));
        assert!(script.contains("_DIFF_CHARS = 6000"));
    }

    #[test]
    fn a_category_is_open_only_where_the_changed_files_leave_it_open() {
        let open = |changes: &[Change]| -> Vec<&str> {
            let open = CATEGORIES.iter().filter(|c| c.is_open(changes));
            open.map(|category| category.name).collect()
        };
        assert_eq!(
            open(&[changed('M', "crates/mike/src/a.rs")]),
            ["architecture"]
        );
        assert!(open(&[changed('A', "crates/mike/src/x/part.rs")]).is_empty());
        assert!(open(&[changed('A', "scripts/new-tool")]).is_empty());
        assert_eq!(open(&[changed('A', "scripts/lib/part.sh")]), ["guides"]);
        assert_eq!(
            open(&[changed('M', "frontend/src/routes/a/+page.svelte")]),
            ["ui_help"]
        );
        assert!(open(&[changed('M', "README.md")]).is_empty());
    }

    #[test]
    fn the_numbers_count_the_files_and_lines_of_the_category_and_no_documents()
    -> Result<(), &'static str> {
        let changes = [
            changed('A', "crates/mike/src/a.rs"),
            changed('M', "crates/mike/src/a_tests.rs"),
            changed('M', "scripts/lib/b.sh"),
            changed('M', "docs/SCHEMA.md"),
        ];
        let lines = BTreeMap::from([
            ("crates/mike/src/a.rs".to_owned(), 20),
            ("crates/mike/src/a_tests.rs".to_owned(), 10),
            ("scripts/lib/b.sh".to_owned(), 10),
            ("docs/SCHEMA.md".to_owned(), 500),
        ]);
        let known = numbers("architecture", &changes, &lines).ok_or("a category")?;
        assert_eq!(known.get("files"), Some(2.0_f64.ln_1p()));
        assert_eq!(known.get("share_of_change"), Some(0.75));
        assert_eq!(known.get("new_files"), Some(0.5));
        assert_eq!(known.get("test_files"), Some(0.5));
        assert!(numbers("another", &changes, &lines).is_none());
        Ok(())
    }

    #[test]
    fn a_long_file_leaves_room_for_the_others() {
        let diff = format!("diff --git a\n{}\ndiff --git b\nshort\n", "x".repeat(500));
        let shown = shared_out(&diff, 100);
        assert_eq!(shown.chars().count(), 100);
        assert!(shown.ends_with("diff --git b\nshort\n"));
        assert_eq!(shared_out(&diff, 5_000), diff);
    }
}
