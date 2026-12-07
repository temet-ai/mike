use super::rule_test_support::new_drop_rule;
use super::{
    FilterConfig, FilterKind, FilterOutcome, FilterRule, apply_request_filter,
    project_scope_matches, rule_applies,
};

const BODY: &[u8] =
    br#"{"system":[{"type":"text","text":"<system-reminder>x</system-reminder>"}]}"#;

fn scoped(project_id: Option<i64>, project_path: Option<&str>) -> FilterRule {
    let mut rule = new_drop_rule(FilterKind::XmlTag, "system-reminder");
    rule.project_id = project_id;
    rule.project_path = project_path.map(str::to_string);
    rule
}

#[test]
fn global_rule_matches_every_request() {
    let rule = scoped(None, None);
    assert!(project_scope_matches(&rule, None));
    assert!(project_scope_matches(&rule, Some(7)));
}

#[test]
fn scoped_rule_matches_only_its_project_id() {
    let rule = scoped(Some(7), Some("/srv/omit/mike"));
    assert!(project_scope_matches(&rule, Some(7)));
    assert!(!project_scope_matches(&rule, Some(8)));
    assert!(!project_scope_matches(&rule, None));
}

#[test]
fn scope_ignores_the_display_path() {
    let rule = scoped(Some(7), Some("/Users/someone/projects/mike"));
    assert!(project_scope_matches(&rule, Some(7)));
}

#[test]
fn rule_with_path_and_no_id_never_matches() {
    let rule = scoped(None, Some("/srv/omit/mike"));
    assert!(!project_scope_matches(&rule, None));
    assert!(!project_scope_matches(&rule, Some(7)));
}

#[test]
fn disabled_rule_does_not_apply() {
    let mut rule = scoped(None, None);
    rule.enabled = false;
    assert!(!rule_applies(&rule, None));
}

#[test]
fn scoped_rule_fires_for_its_project() -> anyhow::Result<()> {
    let cfg = FilterConfig {
        rules: vec![scoped(Some(7), Some("/srv/omit/mike"))],
    };
    match apply_request_filter(BODY, &cfg, Some(7)) {
        FilterOutcome::Rewrote { .. } => Ok(()),
        FilterOutcome::Unchanged => Err(anyhow::anyhow!(
            "a rule scoped to project 7 must fire for a request of project 7"
        )),
    }
}

#[test]
fn scoped_rule_for_other_project_does_not_fire() {
    let cfg = FilterConfig {
        rules: vec![scoped(Some(8), Some("/srv/omit/other"))],
    };
    assert!(matches!(
        apply_request_filter(BODY, &cfg, Some(7)),
        FilterOutcome::Unchanged
    ));
}

#[test]
fn unresolved_scope_rule_does_not_fire_without_a_project() {
    let cfg = FilterConfig {
        rules: vec![scoped(None, Some("/srv/omit/mike"))],
    };
    assert!(matches!(
        apply_request_filter(BODY, &cfg, None),
        FilterOutcome::Unchanged
    ));
}
