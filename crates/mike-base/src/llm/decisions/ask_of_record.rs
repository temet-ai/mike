use serde_json::{Value, json};

use super::learning::reading::THIS_QUESTION;
use crate::store::persistence::{PersistError, PersistHandle};

const RECORD_SQL: &str = "SELECT state, questions FROM decisions.records
      WHERE id = $1 AND point = $2 AND text_withdrawn_at IS NULL AND state <> '{}'";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordKey<'a> {
    pub event: &'a str,
    pub record: i64,
    pub question: &'a str,
}

impl<'a> RecordKey<'a> {
    pub fn written(self) -> String {
        format!("{}/record:{}/{}", self.event, self.record, self.question)
    }

    pub fn read(source_key: &'a str) -> Option<Self> {
        let (event, rest) = source_key.rsplit_once("/record:")?;
        let (record, question) = rest.split_once('/')?;
        let is_whole = !event.is_empty() && !question.is_empty();
        Some(Self {
            event,
            record: record.parse().ok().filter(|_| is_whole)?,
            question,
        })
    }
}

pub fn about(state: Value, questions: Value, question: &str) -> Option<Value> {
    questions.get(question)?;
    Some(json!({ "state": state, "questions": questions, THIS_QUESTION: question }))
}

pub async fn ask_of_record(
    persist: &PersistHandle,
    point: &str,
    key: RecordKey<'_>,
) -> Result<Option<Value>, PersistError> {
    let kept: Option<(Value, Value)> = crate::metrics::time_db("decision_ask_of_record", async {
        sqlx::query_as(RECORD_SQL)
            .bind(key.record)
            .bind(point)
            .fetch_optional(persist.pool())
            .await
    })
    .await?;
    Ok(kept.and_then(|(state, questions)| about(state, questions, key.question)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_names_the_event_the_record_and_the_question() {
        let key = RecordKey {
            event: "search_event:7",
            record: 55,
            question: "result_2",
        };
        assert_eq!(key.written(), "search_event:7/record:55/result_2");
        assert_eq!(RecordKey::read(&key.written()), Some(key));
        for other in [
            "search_event:7",
            "/record:55/result_2",
            "turn:9/record:x/thread",
            "turn:9/record:55",
            "turn:9/record:55/",
        ] {
            assert_eq!(RecordKey::read(other), None, "{other}");
        }
    }

    #[test]
    fn a_question_that_was_not_asked_has_no_ask() {
        let questions = json!({ "thread": { "type": "choice" } });
        let asked = about(json!({ "a": 1 }), questions.clone(), "thread").unwrap_or_default();
        assert_eq!(asked[THIS_QUESTION], "thread");
        assert_eq!(asked["questions"], questions);
        assert_eq!(about(json!({}), questions, "other"), None);
    }
}
