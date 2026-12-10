use uuid::Uuid;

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

pub(super) fn apply_change(rule: &mut FilterRule, change: ScopeChange, machine: Option<Uuid>) {
    match change {
        ScopeChange::Keep => {}
        ScopeChange::Global => set_scope(rule, None, machine),
        ScopeChange::Project(project) => set_scope(rule, Some(project.as_ref()), machine),
    }
}

pub(super) fn set_scope(
    rule: &mut FilterRule,
    project: Option<&ProjectState>,
    machine: Option<Uuid>,
) {
    rule.project_id = project.map(|p| p.id);
    rule.project_uuid = project.map(|p| p.project_uuid);
    rule.project_path = project.map(|p| display_path(p, machine));
}

fn display_path(project: &ProjectState, machine: Option<Uuid>) -> String {
    project
        .locations
        .iter()
        .filter(|l| l.gone_at.is_none() && Some(l.machine_uuid) == machine)
        .min_by(|a, b| {
            a.root_path
                .len()
                .cmp(&b.root_path.len())
                .then(a.location_uuid.cmp(&b.location_uuid))
        })
        .map_or_else(|| project.project_path.clone(), |l| l.root_path.clone())
}
