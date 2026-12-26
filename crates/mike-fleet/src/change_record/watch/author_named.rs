use crate::store::persistence::fleet_repo::FleetPersist as _;
use std::collections::BTreeSet;

use uuid::Uuid;

use super::author::{Authorship, Window};
use crate::change_record::ShellRun;
use crate::change_record::placed::Placed;
use crate::launch::fleet::FleetDefinition;
use crate::launch::fleet::checks::normal;
use crate::launch::fleet::commit::covers;
use crate::launch::fleet::seated::Seated;
use crate::launch::seat_fact::is_fleet_seat;
use crate::store::persistence::change_record::NamedShellCall;
use crate::store::persistence::{PersistError, PersistHandle};

pub fn from_named_calls(calls: &[NamedShellCall]) -> Option<Authorship> {
    let sessions: BTreeSet<i64> = calls.iter().map(|call| call.session_id).collect();
    let [session] = sessions.into_iter().collect::<Vec<_>>()[..] else {
        return None;
    };
    let call = calls
        .iter()
        .filter(|call| call.session_id == session)
        .max_by_key(|call| (call.started, call.tool_use_id))?;
    Some(Authorship::Shell {
        session,
        named_by: Some(call.tool_use_id),
    })
}

pub fn owns(def: &FleetDefinition, task: Option<&str>, path: &str) -> bool {
    let wanted = normal(path);
    task.and_then(|task| def.tasks.get(task))
        .is_some_and(|task| {
            let owned: Vec<String> = task
                .files
                .iter()
                .chain(task.new_files.iter())
                .map(|file| normal(file))
                .collect();
            covers(&owned, &wanted)
        })
}

pub fn by_owner(candidates: &[(i64, bool)]) -> Option<i64> {
    let owners: Vec<i64> = candidates
        .iter()
        .filter(|(_, owns)| *owns)
        .map(|(session, _)| *session)
        .collect();
    match owners[..] {
        [one] => Some(one),
        _ => None,
    }
}

pub fn could_name(runs: &[ShellRun]) -> bool {
    !runs.is_empty()
}

pub async fn named_shell(
    persist: &PersistHandle,
    (root, relative, absolute): (&str, &str, &str),
    window: Window,
    runs: &[ShellRun],
    placed: &Placed,
) -> Result<Option<Authorship>, PersistError> {
    if !could_name(runs) {
        return Ok(None);
    }
    let calls = persist
        .fleet()
        .shell_calls_naming_path(root, (relative, absolute), window.from, window.to, placed)
        .await?;
    Ok(from_named_calls(&calls))
}

async fn owns_as_a_seat(
    persist: &PersistHandle,
    seat: Uuid,
    path: &str,
) -> Result<bool, PersistError> {
    if !is_fleet_seat(persist, seat).await {
        return Ok(false);
    }
    let Some(fleet) = persist.fleet().find_fleet_for_session(seat).await? else {
        return Ok(false);
    };
    let Some((def, run)) = FleetDefinition::from_value(&fleet.definition)
        .ok()
        .zip(fleet.run_id)
    else {
        return Ok(false);
    };
    let seated = Seated::of_run(persist, &run, &def).await;
    Ok(owns(&def, seated.task_of(seat), path))
}

pub async fn owner_among(
    persist: &PersistHandle,
    candidates: &[i64],
    relative: &str,
) -> Result<Option<i64>, PersistError> {
    let mut owning = Vec::with_capacity(candidates.len());
    for identity in persist.session_identities(candidates).await? {
        let owns = owns_as_a_seat(persist, identity.uuid, relative).await?;
        owning.push((identity.id, owns));
    }
    Ok(by_owner(&owning))
}

#[cfg(test)]
#[path = "author_named_tests.rs"]
mod tests;
