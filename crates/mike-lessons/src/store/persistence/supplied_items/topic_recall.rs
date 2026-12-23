use std::collections::HashMap;

use crate::store::persistence::PersistError;
use crate::store::persistence::lessons_repo::LessonsDb;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicRecall {
    pub topic: String,
    pub came: bool,
    pub followed: bool,
}

impl LessonsDb<'_> {
    pub(super) async fn topic_recalls(
        self,
        items: &[i64],
        last_turns: &[i64],
    ) -> Result<HashMap<i64, TopicRecall>, PersistError> {
        if items.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = sqlx::query_file!(
            "src/store/persistence/supplied_items/topic_recalls.sql",
            items,
            last_turns
        )
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let recall = TopicRecall {
                    topic: row.topic,
                    came: row.came,
                    followed: row.followed,
                };
                (row.item_id, recall)
            })
            .collect())
    }
}
