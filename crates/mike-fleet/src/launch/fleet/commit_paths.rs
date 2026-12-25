use crate::store::persistence::fleet_repo::FleetPersist as _;
use uuid::Uuid;

use super::checks::normal;
use super::commit_verify::Verifier;
use super::definition::FleetDefinition;
use super::seated::Seated;
use crate::change_record::writers::change_record_enabled;

const LEFT_OUT_SHOWN: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ownership {
    pub task: String,
    pub seat: String,
    pub owned: Vec<String>,
    pub shared: Vec<String>,
    pub foreign: Vec<String>,
}

pub fn ownership(def: &FleetDefinition, seated: &Seated, session: Uuid) -> Option<Ownership> {
    let seat = seated.seat(session)?;
    let id = seat.task.as_deref()?;
    let task = def.tasks.get(id)?;
    let shared: Vec<String> = def.shared_files.iter().map(|f| normal(f)).collect();
    let foreign = def
        .tasks
        .iter()
        .filter(|(other, _)| other.as_str() != id)
        .flat_map(|(_, t)| t.files.iter().map(|f| normal(f)))
        .filter(|f| !shared.contains(f))
        .collect();
    Some(Ownership {
        task: id.to_string(),
        seat: seat.name.clone(),
        owned: task
            .files
            .iter()
            .chain(&task.new_files)
            .map(|f| normal(f))
            .collect(),
        shared,
        foreign,
    })
}

pub fn covers(prefixes: &[String], path: &str) -> bool {
    prefixes
        .iter()
        .any(|p| path == p || path.starts_with(&format!("{p}/")))
}

pub fn owner_of<'a>(def: &'a FleetDefinition, path: &str) -> Option<(&'a String, &'a str)> {
    if let Some(producer) = super::checks_paths::producer_for(def, path)
        && let Some((id, task)) = def.tasks.get_key_value(producer)
    {
        return Some((id, task.name.as_str()));
    }
    def.tasks.iter().find_map(|(id, t)| {
        let files: Vec<String> = t.files.iter().map(|f| normal(f)).collect();
        covers(&files, path).then_some((id, t.name.as_str()))
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recorded {
    pub mine: Vec<String>,
    pub others: Vec<String>,
    pub others_running: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Chosen {
    pub paths: Vec<String>,
    pub warnings: Vec<String>,
}

pub async fn record_paths(
    verifier: Verifier<'_>,
    def: &FleetDefinition,
    session: Uuid,
) -> Option<Recorded> {
    let persist = verifier.persist?;
    if !change_record_enabled(persist).await {
        return None;
    }
    let identity = persist.session_identity_by_uuid(session).await.ok()??;
    let open = persist.fleet().open_changes(&def.repo).await.ok()?;
    let mut authors: Vec<i64> = open
        .iter()
        .filter_map(|change| change.session_id)
        .filter(|id| *id != identity.id)
        .collect();
    authors.sort_unstable();
    authors.dedup();
    let running = persist.fleet().sessions_running(&authors).await.ok()?;
    let mut recorded = Recorded::default();
    for change in open {
        match change.session_id {
            Some(id) if id == identity.id => recorded.mine.push(change.path),
            Some(id) => {
                if running.contains(&id) {
                    recorded.others_running.push(change.path.clone());
                }
                recorded.others.push(change.path);
            }
            None => {}
        }
    }
    Some(recorded)
}

pub fn choose_automatic(
    owner: &Ownership,
    changed: &[String],
    recorded: &Recorded,
) -> Result<Chosen, String> {
    let mut chosen = Chosen::default();
    let mut unclaimed = Vec::new();
    for path in changed {
        let owned = covers(&owner.owned, path);
        let others = recorded.others.contains(path);
        if owned && others && covers(&owner.shared, path) {
            chosen.warnings.push(format!(
                "`{path}` is a shared file that another session changed last, and is left uncommitted; name the file to commit it"
            ));
        } else if owned && recorded.others_running.contains(path) && !covers(&owner.foreign, path) {
            chosen.warnings.push(format!(
                "`{path}` was last changed by another session that is still running, and is left uncommitted; name the file to commit it"
            ));
        } else if owned || recorded.mine.contains(path) {
            if owned && others && !covers(&owner.foreign, path) {
                chosen.warnings.push(format!(
                    "`{path}` was last changed by another session; it is committed because it is one of task {}'s files",
                    owner.task
                ));
            }
            automatic_file(owner, path.clone(), &mut chosen);
        } else if !others && !covers(&owner.foreign, path) {
            unclaimed.push(path);
        }
    }
    if !unclaimed.is_empty() {
        chosen.warnings.push(format!(
            "{} changed file(s) outside task {}'s files have no recorded author and are not in the commit ({}); name the ones that are yours",
            unclaimed.len(),
            owner.task,
            shown(&unclaimed)
        ));
    }
    if chosen.paths.is_empty() {
        let why = format!(
            "nothing has changed under task {}'s files ({})",
            owner.task,
            owner.owned.join(", ")
        );
        return Err(std::iter::once(why)
            .chain(chosen.warnings)
            .collect::<Vec<_>>()
            .join("; "));
    }
    Ok(chosen)
}

pub fn choose_paths(
    owner: &Ownership,
    changed: &[String],
    asked: &[String],
) -> Result<Chosen, String> {
    if asked.is_empty() {
        return choose_automatic(owner, changed, &Recorded::default());
    }
    let mut chosen = Chosen::default();
    for path in asked {
        let path = normal(path);
        if changed.contains(&path) {
            named_file(owner, path, &mut chosen);
        } else {
            named_folder(owner, changed, &path, &mut chosen);
        }
    }
    if chosen.paths.is_empty() {
        return Err(format!(
            "none of the named paths has changed: {}",
            asked.join(", ")
        ));
    }
    Ok(chosen)
}

fn automatic_file(owner: &Ownership, path: String, chosen: &mut Chosen) {
    if covers(&owner.foreign, &path) && !covers(&owner.shared, &path) {
        chosen.warnings.push(format!(
            "`{path}` belongs to another task and is left uncommitted; name the file explicitly to commit it"
        ));
        return;
    }
    named_file(owner, path, chosen);
}

fn named_file(owner: &Ownership, path: String, chosen: &mut Chosen) {
    if !covers(&owner.owned, &path) && !covers(&owner.shared, &path) {
        chosen.warnings.push(format!(
            "`{path}` is not one of task {}'s files and not a shared file",
            owner.task
        ));
    }
    if covers(&owner.owned, &path) && covers(&owner.foreign, &path) && !covers(&owner.shared, &path)
    {
        chosen.warnings.push(format!(
            "`{path}` also belongs to another task; it is committed because the file was named explicitly"
        ));
    }
    if !chosen.paths.contains(&path) {
        chosen.paths.push(path);
    }
}

fn named_folder(owner: &Ownership, changed: &[String], folder: &str, chosen: &mut Chosen) {
    let under: Vec<&String> = changed
        .iter()
        .filter(|file| file.starts_with(&format!("{folder}/")))
        .collect();
    if under.is_empty() {
        chosen.warnings.push(format!(
            "`{folder}` has not changed, so it is not in the commit"
        ));
        return;
    }
    let (theirs, taken): (Vec<&String>, Vec<&String>) = under
        .into_iter()
        .partition(|file| covers(&owner.foreign, file) && !covers(&owner.shared, file));
    for file in taken {
        if !chosen.paths.contains(file) {
            chosen.paths.push(file.clone());
        }
    }
    if !theirs.is_empty() {
        chosen.warnings.push(left_out(folder, &theirs));
    }
}

fn left_out(folder: &str, theirs: &[&String]) -> String {
    format!(
        "`{folder}` is a folder; {} changed file(s) under it belong to another task and are not in the commit ({}). Name a file itself to commit it",
        theirs.len(),
        shown(theirs)
    )
}

fn shown(files: &[&String]) -> String {
    let named: Vec<&str> = files
        .iter()
        .take(LEFT_OUT_SHOWN)
        .map(|file| file.as_str())
        .collect();
    match files.len().saturating_sub(LEFT_OUT_SHOWN) {
        0 => named.join(", "),
        more => format!("{}, and {more} more", named.join(", ")),
    }
}

#[cfg(test)]
#[path = "commit_paths_tests.rs"]
mod tests;
