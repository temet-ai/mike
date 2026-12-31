use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::gather::read_again;
use super::hydrate::{TEXTS_AT_ONCE, about_its_question, texts_of};
use super::reading::THIS_QUESTION;
use super::told::{Told, Why};
use super::{ExampleKey, NewExample, axis_of};
use crate::llm::decisions::Question;
use crate::llm::decisions::ours::fit::{sheet_chars, within};
use crate::llm::decisions::ours::prompt::{Asks, letter, stored_text, user};
use crate::llm::decisions::trace::take_features;
use crate::store::persistence::{PersistError, PersistHandle};

const EXAMPLES: &str = "SELECT id, point, variant, axis, item_key, group_key, decided_at, known_at,
       source, source_version, source_key, writer, target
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
    #[serde(skip)]
    pub source_version: i32,
    #[serde(skip)]
    pub source_key: String,
    pub writer: String,
    pub target: String,
}

impl Example {
    pub fn with_text(&self, ask: Value) -> NewExample {
        NewExample {
            point: self.point.clone(),
            variant: self.variant.clone(),
            axis: self.axis.clone(),
            item_key: self.item_key.clone(),
            group_key: self.group_key.clone(),
            session_id: None,
            decided_at: self.decided_at,
            available_at: self.known_at,
            features: json!({}),
            target: self.target.clone(),
            incumbent: None,
            ask: Some(ask),
            writer: self.writer.clone(),
            source: self.source.clone(),
            source_version: self.source_version,
            source_key: self.source_key.clone(),
        }
    }

    pub fn key(&self) -> ExampleKey {
        ExampleKey {
            point: self.point.clone(),
            variant: self.variant.clone(),
            axis: self.axis.clone(),
            item_key: self.item_key.clone(),
            source: self.source.clone(),
            source_version: self.source_version,
            source_key: self.source_key.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    #[serde(flatten)]
    pub example: Example,
    pub user: String,
    pub answer: String,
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

pub(super) fn written(
    point: &str,
    axis: &str,
    ask: Value,
    target: &str,
) -> Result<(String, String), Why> {
    let mut ask = about_its_question(ask, axis).ok_or(Why::NoQuestion)?;
    if let Some(state) = ask.get_mut("state") {
        take_features(state);
    }
    let asked = || {
        let key = ask.get(THIS_QUESTION)?.as_str()?;
        let question = Question::deserialize(ask.get("questions")?.get(key)?).ok()?;
        let state = within(ask.get("state")?, *sheet_chars(point).first()?, stored_text);
        user(&state, &question).ok()
    };
    let (user, asks) = asked().ok_or(Why::NoQuestion)?;
    let answer = answer(&asks, target).ok_or(Why::NotOffered)?;
    Ok((user, answer))
}

fn under_the_question_it_answers(example: &Example, ask: &Value) -> Example {
    let named = ask.get(THIS_QUESTION).and_then(Value::as_str);
    Example {
        axis: named.map_or_else(|| example.axis.clone(), axis_of),
        ..example.clone()
    }
}

struct Writing<Take> {
    told: Told,
    take: Take,
}

impl<Take: FnMut(Line) -> std::io::Result<()>> Writing<Take> {
    fn left(&mut self, example: &Example, why: Why) {
        self.told.left((&example.point, &example.axis), why);
    }

    fn write(&mut self, example: &Example, asked: Example, ask: Value) -> Result<(), PersistError> {
        match written(&asked.point, &asked.axis, ask, &asked.target) {
            Ok((user, answer)) => {
                self.told.written((&example.point, &example.axis));
                (self.take)(Line {
                    example: asked,
                    user,
                    answer,
                })
                .map_err(|error| PersistError::DataInvariant(error.to_string()))
            }
            Err(why) => {
                self.left(example, why);
                Ok(())
            }
        }
    }
}

async fn examples_of(
    persist: &PersistHandle,
    point: Option<&str>,
) -> Result<Vec<Example>, PersistError> {
    crate::metrics::time_db("training_set_examples", async {
        Ok(sqlx::query_as(EXAMPLES)
            .bind(point)
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

pub async fn lines(
    persist: &PersistHandle,
    point: Option<&str>,
    take: impl FnMut(Line) -> std::io::Result<()>,
) -> Result<Told, PersistError> {
    let mut writing = Writing {
        told: Told::default(),
        take,
    };
    let mut textless = Vec::new();
    for batch in examples_of(persist, point).await?.chunks(TEXTS_AT_ONCE) {
        let ids: Vec<i64> = batch.iter().map(|example| example.id).collect();
        let mut texts = texts_of(persist, &ids).await?;
        for example in batch {
            match texts.remove(&example.id) {
                Some(Some(ask)) => writing.write(example, example.clone(), ask)?,
                Some(None) => textless.push(example.clone()),
                None => writing.left(example, Why::Gone),
            }
        }
    }
    let mut again = read_again(persist, &textless).await?;
    for example in &textless {
        match again.remove(&example.id).unwrap_or(Err(Why::NoText)) {
            Ok(ask) => {
                let asked = under_the_question_it_answers(example, &ask);
                writing.write(example, asked, ask)?;
            }
            Err(why) => writing.left(example, why),
        }
    }
    Ok(writing.told)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask() -> Value {
        json!({
            "state": {"ask": "fix it", "said": "done", "_learning": {"which": {"words": 2.0}}},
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
        assert_eq!(of("m1").as_deref(), Ok("A"));
        assert_eq!(of("new").as_deref(), Ok("B"));
        assert_eq!(of("never_offered"), Err(Why::NotOffered));
    }

    #[test]
    fn written_example_without_its_question_is_left_out() {
        for (axis, ask) in [("delivery", ask()), ("check_happened", json!({}))] {
            assert_eq!(
                written("turn_judge", axis, ask, "true"),
                Err(Why::NoQuestion)
            );
        }
    }
}
