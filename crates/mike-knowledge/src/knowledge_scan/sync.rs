use super::declared::DeclaredSource;
use super::files::{Scope, SourceKind};
use super::machine::{CHECKOUT_INSTRUCTIONS, INSTRUCTIONS_SOURCE};
use crate::store::persistence::project_knowledge::{MEMORY_SOURCE, SKILLS_SOURCE};
use crate::workspace::home_folder::holds_claude_home;
use std::path::{Path, PathBuf};

#[cfg(test)]
pub(super) use super::scan_test_support::{ScanMemo, scan_machine};

pub(crate) struct Spec {
    pub name: String,
    pub kind: SourceKind,
    pub root: PathBuf,
    pub scope: Scope,
    pub declared: bool,
}

impl From<DeclaredSource> for Spec {
    fn from(source: DeclaredSource) -> Self {
        Self {
            name: source.name,
            kind: SourceKind::Tree,
            root: source.root,
            scope: Scope {
                excludes: source.excludes,
                ..Scope::default()
            },
            declared: true,
        }
    }
}

pub(super) fn boundary(
    kind: SourceKind,
    checkout: Option<&str>,
    claude_home: &Path,
) -> Option<PathBuf> {
    checkout
        .map(PathBuf::from)
        .filter(|checkout| kind != SourceKind::Memory && !holds_claude_home(checkout, claude_home))
}

pub fn encode_project_dir(root_path: &str) -> String {
    root_path
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

pub(super) fn builtin_specs(root_path: &str, claude_home: &Path) -> Vec<Spec> {
    let home_of_claude = Path::new(root_path).join(".claude") == claude_home;
    let memory = Spec {
        name: MEMORY_SOURCE.to_owned(),
        kind: SourceKind::Memory,
        root: claude_home
            .join("projects")
            .join(encode_project_dir(root_path))
            .join("memory"),
        scope: Scope::default(),
        declared: false,
    };
    let instructions = Spec {
        name: INSTRUCTIONS_SOURCE.to_owned(),
        kind: SourceKind::Instructions,
        root: PathBuf::from(root_path),
        scope: Scope {
            includes: location_instructions(home_of_claude),
            ..Scope::default()
        },
        declared: false,
    };
    if home_of_claude {
        return vec![memory, instructions];
    }
    let skills = Spec {
        name: SKILLS_SOURCE.to_owned(),
        kind: SourceKind::Skills,
        root: Path::new(root_path).join(".claude").join("skills"),
        scope: Scope::default(),
        declared: false,
    };
    vec![memory, skills, instructions]
}

fn location_instructions(home_of_claude: bool) -> Vec<String> {
    CHECKOUT_INSTRUCTIONS
        .iter()
        .filter(|path| !(home_of_claude && path.starts_with(".claude/")))
        .map(|path| (*path).to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{boundary, builtin_specs, encode_project_dir};
    use crate::knowledge_scan::files::SourceKind;
    use std::path::Path;

    #[test]
    fn builtin_specs_include_a_checkout_instructions_source_limited_to_the_named_paths() {
        let specs = builtin_specs("/work/repo", Path::new("/home/x/.claude"));
        let instructions = specs
            .iter()
            .find(|spec| spec.name == "instructions")
            .map(|spec| (spec.kind, spec.root.as_path(), spec.scope.includes.clone()));
        assert_eq!(
            instructions,
            Some((
                SourceKind::Instructions,
                Path::new("/work/repo"),
                vec![
                    "CLAUDE.md".to_owned(),
                    "AGENTS.md".to_owned(),
                    ".claude/rules".to_owned(),
                    ".claude/agents".to_owned(),
                ]
            ))
        );
    }

    #[test]
    fn builtin_specs_home_location_leaves_machine_sources_to_the_machine() {
        let specs = builtin_specs("/home/x", Path::new("/home/x/.claude"));
        let names: Vec<&str> = specs.iter().map(|spec| spec.name.as_str()).collect();
        assert_eq!(names, vec!["claude-memory", "instructions"]);
        assert_eq!(
            specs[1].scope.includes,
            vec!["CLAUDE.md".to_owned(), "AGENTS.md".to_owned()]
        );
        assert_eq!(
            specs[0].root,
            Path::new("/home/x/.claude/projects/-home-x/memory")
        );
    }

    #[test]
    fn boundary_is_the_checkout_except_for_the_operators_own_folders() {
        let home = Path::new("/home/x/.claude");
        for kind in [
            SourceKind::Skills,
            SourceKind::Tree,
            SourceKind::Instructions,
        ] {
            assert_eq!(
                boundary(kind, Some("/work/repo"), home).as_deref(),
                Some(Path::new("/work/repo"))
            );
            assert_eq!(boundary(kind, Some("/home/x"), home), None);
            assert_eq!(boundary(kind, Some("/home/x/.claude"), home), None);
            assert_eq!(boundary(kind, None, home), None);
        }
        assert_eq!(boundary(SourceKind::Memory, Some("/work/repo"), home), None);
    }

    #[test]
    fn encode_project_dir_replaces_every_non_alphanumeric_character() {
        assert_eq!(
            encode_project_dir("/Users/vimes/projects/temet/temet-proxy"),
            "-Users-vimes-projects-temet-temet-proxy"
        );
        assert_eq!(
            encode_project_dir("/mnt/data/projects/a.b_c"),
            "-mnt-data-projects-a-b-c"
        );
    }
}
