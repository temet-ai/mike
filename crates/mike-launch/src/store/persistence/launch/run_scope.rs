use super::RunScope;
use crate::store::persistence::PersistError;
use crate::store::persistence::project_state::Selection;

pub fn same_root(root: &str, path: &str) -> bool {
    root.trim_end_matches('/') == path.trim_end_matches('/')
}

impl crate::store::persistence::launch_repo::LaunchDb<'_> {
    pub async fn run_scope_at(self, folder: Option<&str>) -> Result<RunScope, PersistError> {
        let Some(folder) = folder else {
            return Ok(RunScope::default());
        };
        let host = self.host_machine();
        if let Some(machine) = host
            && let Some(located) = self.locate_path(machine, folder).await?
        {
            return Ok(RunScope {
                project_id: Some(located.project_id),
                location_uuid: same_root(&located.root_path, folder)
                    .then_some(located.location_uuid),
            });
        }
        match self.select_project_id(folder, host).await {
            Ok(id) => Ok(RunScope {
                project_id: Some(id),
                location_uuid: None,
            }),
            Err(Selection::Db(error)) => Err(error),
            Err(_) => Ok(RunScope::default()),
        }
    }
}
