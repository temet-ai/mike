use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::hydrate::{TEXTS_AT_ONCE, about_its_question, texts_of};
use super::reading::THIS_QUESTION;
use crate::llm::decisions::Question;
use crate::llm::decisions::ours::fit::{sheet_chars, within};
use crate::llm::decisions::ours::prompt::{Asks, letter, stored_text, user};
use crate::store::persistence::{PersistError, PersistHandle};

const EXAMPLES: &str = "SELECT id, point, variant, axis, item_key, group_key, decided_at, known_at,
       source, writer, target
  FROM decisions.learning_evidence
 WHERE role = 'fit' AND ($1::text IS NULL OR point = $1)
 ORDER BY id";

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct Example {
    pub id: i64,
    pub point: String,
    pub variant: String,
    pub axis: String,
    pub item_key: String,
    pub group_key: String,
    pub decided_at: DateTime<Utc>,
    pub known_at: DateTime<Utc>,
    pub source: String,
    pub writer: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    #[serde(flatten)]
    pub example: Example,
    pub user: String,
    pub answer: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct Left {
    pub without_text: usize,
    pub without_an_answer: usize,
}

fn answer(asks: &Asks, target: &str) -> Option<String> {
    match asks {
        Asks::YesOrNo => match target {
            "true" => Some("yes".to_owned()),
            "false" => Some("no".to_owned()),
            _ => None,
        },
        Asks::OneOf(keys) => {
            let at = keys.iter().position(|key| key == target)?;
            letter(at).map(String::from)
        }
        Asks::Level(levels) => {
            let level = target.parse::<usize>().ok()?;
            (level < *levels).then(|| level.to_string())
        }
    }
}

pub fn written(point: &str, axis: &str, ask: Value, target: &str) -> Option<(String, String)> {
    let ask = about_its_question(ask, axis)?;
    let key = ask.get(THIS_QUESTION)?.as_str()?;
    let question = Question::deserialize(ask.get("questions")?.get(key)?).ok()?;
    let state = within(ask.get("state")?, *sheet_chars(point).first()?, stored_text);
    let (user, asks) = user(&state, &question).ok()?;
    Some((user, answer(&asks, target)?))
}

pub async fn lines(
    persist: &PersistHandle,
    point: Option<&str>,
    mut take: impl FnMut(Line) -> std::io::Result<()>,
) -> Result<Left, PersistError> {
    let examples: Vec<Example> = crate::metrics::time_db("training_set_examples", async {
        Ok::<_, PersistError>(
            sqlx::query_as(EXAMPLES)
                .bind(point)
                .fetch_all(persist.pool())
                .await?,
        )
    })
    .await?;
    let mut left = Left::default();
    for batch in examples.chunks(TEXTS_AT_ONCE) {
        let ids: Vec<i64> = batch.iter().map(|example| example.id).collect();
        let mut texts = texts_of(persist, &ids, false).await?;
        for example in batch {
            let Some(ask) = texts.remove(&example.id) else {
                left.without_text += 1;
                continue;
            };
            match written(&example.point, &example.axis, ask, &example.target) {
                Some((user, answer)) => take(Line {
                    example: example.clone(),
                    user,
                    answer,
                })
                .map_err(|error| PersistError::DataInvariant(error.to_string()))?,
                None => left.without_an_answer += 1,
            }
        }
    }
    Ok(left)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn ask() -> Value {
        json!({
            "state": {"ask": "fix it", "said": "done"},
            "questions": {
                "check_happened": {"type": "noul", "instructions": "Did a check run?",
                    "criteria": {"true": "One ran.", "false": "None ran."}},
                "which": {"type": "choice", "instructions": "Which one?",
                    "criteria": {"new": "a new one", "m1": "the first"}},
            },
        })
    }

    #[test]
    fn written_example_reads_as_the_model_is_asked_live() {
        let (user, answer) =
            written("turn_judge", "check_happened", ask(), "true").unwrap_or_default();
        assert_eq!(
            user,
            "State:\n{\"ask\": \"fix it\", \"said\": \"done\"}\n\nQuestion: Did a check run?\nyes: One ran.\nno: None ran.\n\nAnswer yes or no."
        );
        assert_eq!(answer, "yes");
    }

    #[test]
    fn written_choice_answers_with_the_letter_of_its_option() {
        let of = |target| written("mail_reply_link", "which", ask(), target).map(|(_, a)| a);
        assert_eq!(of("m1").as_deref(), Some("A"));
        assert_eq!(of("new").as_deref(), Some("B"));
        assert_eq!(of("never_offered"), None);
    }

    #[test]
    fn written_example_without_its_question_is_left_out() {
        assert_eq!(written("turn_judge", "delivery", ask(), "true"), None);
        assert_eq!(
            written("turn_judge", "check_happened", json!({}), "true"),
            None
        );
    }
}
