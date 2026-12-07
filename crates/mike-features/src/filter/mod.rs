pub mod block_walk;
pub mod content_blocks;
pub mod matcher;
pub mod replay;
pub mod rule_deserialize;
pub mod rule_validation;
pub mod service;
pub mod stage;
pub mod style_check;
pub mod types;

#[cfg(test)]
pub mod content_blocks_edge_case_tests;
#[cfg(test)]
pub mod content_blocks_slice_tests;
#[cfg(test)]
pub mod content_blocks_splice_tests;
#[cfg(test)]
pub mod content_blocks_test_support;
#[cfg(test)]
pub mod content_blocks_tests;
#[cfg(test)]
pub mod rule_apply_and_codepoint_tests;
#[cfg(test)]
pub mod rule_deserialize_tests;
#[cfg(test)]
pub mod rule_scope_tests;
#[cfg(test)]
pub mod rule_test_support;
#[cfg(test)]
pub mod rule_validation_tests;

pub use types::FilterOutcome;
pub use types::{FilterAction, FilterConfig, FilterKind, FilterRule, RuleSource};

pub fn apply_request_filter(
    raw: &[u8],
    cfg: &FilterConfig,
    project_id: Option<i64>,
) -> FilterOutcome {
    if !cfg.rules.iter().any(|r| rule_applies(r, project_id)) {
        return FilterOutcome::Unchanged;
    }
    content_blocks::transform_body(raw, cfg, project_id)
}

pub fn normalize_title(title: Option<String>) -> Option<String> {
    title.filter(|t| !t.trim().is_empty())
}

pub fn rule_applies(rule: &FilterRule, project_id: Option<i64>) -> bool {
    rule.enabled && project_scope_matches(rule, project_id)
}

pub fn project_scope_matches(rule: &FilterRule, project_id: Option<i64>) -> bool {
    match rule.project_id {
        Some(scope) => project_id == Some(scope),
        None => rule.project_path.is_none(),
    }
}
