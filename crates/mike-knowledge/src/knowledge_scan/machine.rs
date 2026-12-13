use std::path::Path;

use super::files::{Scope, SourceKind};
use super::sync::Spec;

use crate::store::persistence::project_knowledge::{AGENTS_SOURCE, RULES_SOURCE, SKILLS_SOURCE};

pub const AGENT_MEMORY_SOURCE: &str = "agent-memory";
pub const INSTRUCTIONS_SOURCE: &str = "instructions";

const GLOBAL_INSTRUCTIONS_FILE: &str = "CLAUDE.md";

pub(super) const CHECKOUT_INSTRUCTIONS: [&str; 4] =
    ["CLAUDE.md", "AGENTS.md", ".claude/rules", ".claude/agents"];

#[cfg(test)]
#[derive(Default)]
pub(super) struct MachinePlan {
    pub present: Vec<Spec>,
    pub missing: Vec<Spec>,
}

fn spec(name: &str, kind: SourceKind, root: std::path::PathBuf) -> Spec {
    Spec {
        name: name.to_owned(),
        kind,
        root,
        scope: Scope::default(),
        declared: false,
    }
}

pub(super) fn machine_specs(claude_home: &Path) -> [Spec; 4] {
    let mut rules = spec(
        RULES_SOURCE,
        SourceKind::Instructions,
        claude_home.join("rules"),
    );
    rules.scope.extras = vec![claude_home.join(GLOBAL_INSTRUCTIONS_FILE)];
    [
        spec(
            AGENTS_SOURCE,
            SourceKind::Instructions,
            claude_home.join("agents"),
        ),
        rules,
        spec(
            SKILLS_SOURCE,
            SourceKind::Skills,
            claude_home.join("skills"),
        ),
        spec(
            AGENT_MEMORY_SOURCE,
            SourceKind::Memory,
            claude_home.join("agent-memory"),
        ),
    ]
}

#[cfg(test)]
pub(super) async fn plan(claude_home: &Path) -> MachinePlan {
    let mut plan = MachinePlan::default();
    for spec in machine_specs(claude_home) {
        let present = tokio::fs::metadata(&spec.root)
            .await
            .is_ok_and(|meta| meta.is_dir());
        if present {
            plan.present.push(spec);
        } else {
            plan.missing.push(spec);
        }
    }
    plan
}
