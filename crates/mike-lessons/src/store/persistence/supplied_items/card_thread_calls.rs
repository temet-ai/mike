use std::collections::HashMap;

use crate::store::persistence::PersistError;

const READ: &str = "work_thread_get";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadCall {
    pub tool_name: String,
    pub slug: String,
}

impl ThreadCall {
    pub fn reads(&self) -> bool {
        self.tool_name.ends_with(READ)
    }
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub(super) async fn card_thread_calls(
        self,
        items: &[i64],
    ) -> Result<HashMap<i64, ThreadCall>, PersistError> {
        let rows = sqlx::query_file!(
            "src/store/persistence/supplied_items/card_thread_calls.sql",
            items,
        )
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let call = ThreadCall {
                    tool_name: row.tool_name,
                    slug: row.slug,
                };
                (row.item_id, call)
            })
            .collect())
    }
}
