use super::invalid;
use super::locations::ProjectIdentity;
use crate::store::persistence::PersistError;
use crate::store::persistence::project_state::Selection;

pub fn selection_error(selector: &str, selection: Selection) -> PersistError {
    match selection {
        Selection::Db(error) => error,
        Selection::Ambiguous { candidates } => invalid(&format!(
            "Project `{selector}` is ambiguous. It matches: {}. Pass one of these project UUIDs.",
            candidates.join("; ")
        )),
        Selection::Unknown { near } if near.is_empty() => invalid(&format!(
            "Unknown project `{selector}`: it is not a project UUID, numeric id, path, name or folder name, and no project's name or path contains it. Use list_project_locations."
        )),
        Selection::Unknown { near } => invalid(&format!(
            "Unknown project `{selector}`: it is not a project UUID, numeric id, path, name or folder name. Projects whose name or path contains it: {}. Pass a project UUID.",
            near.join("; ")
        )),
    }
}

impl crate::store::persistence::knowledge_repo::KnowledgeDb<'_> {
    pub async fn select_knowledge_project(
        self,
        selector: &str,
    ) -> Result<ProjectIdentity, PersistError> {
        crate::metrics::time_db("knowledge_select_project", async {
            let id = self
                .select_project_id(selector, self.host_machine())
                .await
                .map_err(|selection| selection_error(selector, selection))?;
            self.project_identity(id)
                .await?
                .ok_or_else(|| selection_error(selector, Selection::Unknown { near: vec![] }))
        })
        .await
    }
}
