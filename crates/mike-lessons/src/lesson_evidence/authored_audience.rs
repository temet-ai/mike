use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::types::Json;

use super::reviews::AUDIENCE_AXIS;
use super::sync::rows;
use crate::lesson_proposer::audience_pass;
use crate::llm::decisions::learning::{NewExample, made_from};
use crate::store::persistence::lessons::audience::LessonForAudience;
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct StatedRow {
    pub id: i64,
    pub project_id: Option<i64>,
    pub kind: String,
    pub text: String,
    pub topic: Option<String>,
    pub created_at: DateTime<Utc>,
    pub session_id: i64,
    pub audience: String,
    pub writer: String,
    pub source: String,
    pub source_version: i32,
    pub source_key: String,
    pub item_key: String,
    pub available_at: DateTime<Utc>,
    pub group_key: String,
    pub origins: Json<Vec<Value>>,
}

pub fn of_stated(row: &StatedRow) -> Option<NewExample> {
    let lesson = [LessonForAudience {
        id: row.id,
        revision: 1,
        project_id: row.project_id,
        kind: row.kind.clone(),
        text: row.text.clone(),
        topic: row.topic.clone(),
    }];
    let item = audience_pass::items(&lesson).into_iter().next()?;
    Some(NewExample {
        point: audience_pass::POINT.to_owned(),
        variant: audience_pass::QUESTION_SET.to_owned(),
        axis: AUDIENCE_AXIS.to_owned(),
        item_key: row.item_key.clone(),
        group_key: row.group_key.clone(),
        session_id: Some(row.session_id),
        decided_at: row.created_at,
        available_at: row.available_at,
        features: Value::Object(item.features),
        target: row.audience.clone(),
        incumbent: None,
        ask: Some(made_from(
            json!({
                "state": audience_pass::state(&lesson),
                "questions": audience_pass::questions(&lesson),
            }),
            row.origins.0.iter().cloned(),
        )),
        writer: row.writer.clone(),
        source: row.source.clone(),
        source_version: row.source_version,
        source_key: row.source_key.clone(),
    })
}

pub async fn examples(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<NewExample>, PersistError> {
    let stated: Vec<StatedRow> =
        rows(persist, include_str!("sql/stated_audiences.sql"), since).await?;
    Ok(stated.iter().filter_map(of_stated).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lesson_evidence::reviews::{AUTHORED_AUDIENCE, VERSION};

    #[test]
    fn a_stated_audience_is_an_example_with_the_numbers_a_live_question_carries() {
        let at = DateTime::UNIX_EPOCH;
        let example = of_stated(&StatedRow {
            id: 7,
            project_id: Some(3),
            kind: "warning".to_owned(),
            text: "Never push without the operator.".to_owned(),
            topic: None,
            created_at: at,
            session_id: 5,
            audience: "any".to_owned(),
            writer: "session".to_owned(),
            source: AUTHORED_AUDIENCE.to_owned(),
            source_version: VERSION,
            source_key: "lesson:7".to_owned(),
            item_key: "lesson:7/rev:1".to_owned(),
            available_at: at,
            group_key: "session:5".to_owned(),
            origins: Json(Vec::new()),
        });
        let found = example.map(|e| {
            (
                e.axis,
                e.target,
                e.incumbent,
                e.features["kind_warning"].clone(),
            )
        });
        assert_eq!(
            found,
            Some(("audience_*".to_owned(), "any".to_owned(), None, json!(1.0)))
        );
    }
}
