use serde_json::{Value, json};
use uuid::Uuid;

use super::definition::FleetDefinition;
use crate::store::persistence::project_state::{CheckKind, CheckSetter, LocatedPath};
use crate::store::persistence::{PersistError, PersistHandle};

async fn located(
    persist: &PersistHandle,
    machine: Uuid,
    def: &FleetDefinition,
) -> Result<Option<LocatedPath>, PersistError> {
    if def.repo.trim().is_empty() {
        return Ok(None);
    }
    persist.locate_path(machine, def.repo.trim()).await
}

pub async fn fill_from_project(
    persist: &PersistHandle,
    machine: Uuid,
    def: &mut FleetDefinition,
) -> Result<Vec<&'static str>, PersistError> {
    let branch_empty = def.branch.trim().is_empty();
    let test_empty = def.check.test_command.trim().is_empty();
    if !branch_empty && !test_empty {
        return Ok(Vec::new());
    }
    let Some(found) = located(persist, machine, def).await? else {
        return Ok(Vec::new());
    };
    let Some(state) = persist.project_state(found.project_id).await? else {
        return Ok(Vec::new());
    };
    let mut filled = Vec::new();
    if branch_empty
        && let Some(branch) = state
            .locations
            .iter()
            .find(|location| location.location_uuid == found.location_uuid)
            .and_then(|location| location.default_branch.as_deref())
            .map(str::trim)
            .filter(|branch| !branch.is_empty())
    {
        def.branch = branch.to_owned();
        filled.push("branch");
    }
    if test_empty
        && let Some(test) = state.checks.test.as_ref()
        && !test.command.trim().is_empty()
    {
        def.check.test_command = test.command.trim().to_owned();
        filled.push("check.test_command");
    }
    Ok(filled)
}

pub async fn record_fleet_test_command(
    persist: &PersistHandle,
    machine: Uuid,
    def: &FleetDefinition,
) -> Result<(), PersistError> {
    let command = def.check.test_command.trim();
    if command.is_empty() {
        return Ok(());
    }
    if let Some(found) = located(persist, machine, def).await? {
        persist
            .set_project_check(
                found.project_id,
                CheckKind::Test,
                command,
                CheckSetter::Fleet,
            )
            .await?;
    }
    Ok(())
}

pub fn write_filled(value: &mut Value, def: &FleetDefinition, filled: &[&str]) {
    let Some(fields) = value.as_object_mut() else {
        return;
    };
    for name in filled {
        match *name {
            "branch" => {
                fields.insert("branch".to_owned(), json!(def.branch));
            }
            "check.test_command" => {
                let check = fields.entry("check").or_insert_with(|| json!({}));
                if let Some(check) = check.as_object_mut() {
                    check.insert("test_command".to_owned(), json!(def.check.test_command));
                }
            }
            _ => {}
        }
    }
}

pub async fn apply(
    persist: &PersistHandle,
    value: &mut Value,
    def: &mut FleetDefinition,
) -> Result<Vec<&'static str>, PersistError> {
    let Some(machine) = persist.host_machine() else {
        return Ok(Vec::new());
    };
    record_fleet_test_command(persist, machine, def).await?;
    let filled = fill_from_project(persist, machine, def).await?;
    write_filled(value, def, &filled);
    Ok(filled)
}
