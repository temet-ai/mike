use std::collections::HashSet;
use std::sync::Mutex;

use super::{FilterServiceError, OptionalField};
use crate::filter::FilterRule;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::project_state::{ProjectState, Selection};

pub(super) enum ScopeChange {
    Keep,
    Global,
    Project(Box<ProjectState>),
}

pub(super) async fn resolve_selector(
    persist: &PersistHandle,
    selector: Option<&str>,
) -> Result<Option<ProjectState>, FilterServiceError> {
    let Some(selector) = selector.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    match persist
        .select_project(selector, persist.host_machine())
        .await
    {
        Ok(project) => Ok(Some(project)),
        Err(Selection::Db(error)) => Err(FilterServiceError::Persistence(error)),
        Err(selection) => Err(FilterServiceError::Project(selection)),
    }
}

pub(super) async fn resolve_change(
    persist: &PersistHandle,
    field: OptionalField<String>,
) -> Result<ScopeChange, FilterServiceError> {
    match field {
        OptionalField::Absent => Ok(ScopeChange::Keep),
        OptionalField::Null => Ok(ScopeChange::Global),
        OptionalField::Some(selector) => Ok(resolve_selector(persist, Some(&selector))
            .await?
            .map_or(ScopeChange::Global, |project| {
                ScopeChange::Project(Box::new(project))
            })),
    }
}

pub(super) fn apply_change(rule: &mut FilterRule, change: ScopeChange) {
    match change {
        ScopeChange::Keep => {}
        ScopeChange::Global => set_scope(rule, None),
        ScopeChange::Project(project) => set_scope(rule, Some(project.as_ref())),
    }
}

pub(super) fn set_scope(rule: &mut FilterRule, project: Option<&ProjectState>) {
    rule.project_id = project.map(|p| p.id);
    rule.project_uuid = project.map(|p| p.project_uuid);
    rule.project_path = project.map(|p| p.project_path.clone());
}

pub(super) fn is_unresolved_scope(rule: &FilterRule) -> bool {
    rule.project_id.is_none() && rule.project_path.is_some()
}

#[derive(Default)]
pub(super) struct UnresolvedScopeLog {
    logged: Mutex<HashSet<i64>>,
}

impl UnresolvedScopeLog {
    pub(super) fn note(&self, rules: &[FilterRule]) {
        let mut logged = match self.logged.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        for rule in rules.iter().filter(|r| is_unresolved_scope(r)) {
            if logged.insert(rule.id) {
                tracing::warn!(
                    rule_id = rule.id,
                    scope_path = rule.project_path.as_deref().unwrap_or_default(),
                    "filter rule names a project path that matches no single project; it applies to no request until its project is set"
                );
            }
        }
    }
}
