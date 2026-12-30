use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;

use serde_json::Value;

use super::example::axis_of;
use super::reading::THIS_QUESTION;
use super::text::digest_of_text;
use crate::store::persistence::{PersistError, PersistHandle};

const EVERY_AXIS: &str = "*";
pub(super) const TEXTS_AT_ONCE: usize = 100;

pub type Rebuilding<'a> =
    Pin<Box<dyn Future<Output = Result<Option<Value>, PersistError>> + Send + 'a>>;

#[derive(Clone, Copy)]
pub struct Rebuilder {
    pub source: &'static str,
    pub source_version: i32,
    pub rebuild: for<'a> fn(&'a PersistHandle, &'a str) -> Rebuilding<'a>,
}

static REBUILDERS: OnceLock<Vec<Rebuilder>> = OnceLock::new();

pub fn install_rebuilders(rebuilders: Vec<Rebuilder>) {
    REBUILDERS.get_or_init(|| rebuilders);
}

#[derive(sqlx::FromRow)]
struct Stored {
    id: i64,
    source: String,
    source_version: i32,
    source_key: String,
    ask_digest: Option<String>,
    ask: Option<Value>,
}

async fn stored(
    persist: &PersistHandle,
    examples: &[i64],
    whole_call: bool,
) -> Result<Vec<Stored>, PersistError> {
    crate::metrics::time_db("learning_text_of_example", async {
        Ok(sqlx::query_as(include_str!("sql/texts_of_examples.sql"))
            .bind(examples)
            .bind(whole_call)
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

async fn rebuilt(persist: &PersistHandle, stored: &Stored) -> Result<Option<Value>, PersistError> {
    let mut known = REBUILDERS.get().into_iter().flatten();
    let rebuilder = known
        .find(|one| (one.source, one.source_version) == (&stored.source, stored.source_version));
    match rebuilder {
        Some(rebuilder) => (rebuilder.rebuild)(persist, &stored.source_key).await,
        None => Ok(None),
    }
}

async fn exact_text(
    persist: &PersistHandle,
    mut stored: Stored,
) -> Result<Option<Value>, PersistError> {
    let text = match stored.ask.take() {
        Some(ask) => Some(ask),
        None => rebuilt(persist, &stored).await?,
    };
    let is_exact = |text: &Value| {
        let wanted = stored.ask_digest.as_ref();
        wanted.is_none_or(|digest| digest_of_text(text).as_ref() == Some(digest))
    };
    Ok(text.filter(is_exact))
}

pub async fn text_of(
    persist: &PersistHandle,
    example: i64,
    whole_call: bool,
) -> Result<Option<Value>, PersistError> {
    let mut texts = texts_of(persist, &[example], whole_call).await?;
    Ok(texts.remove(&example))
}

pub async fn texts_of(
    persist: &PersistHandle,
    examples: &[i64],
    whole_call: bool,
) -> Result<HashMap<i64, Value>, PersistError> {
    let mut texts = HashMap::new();
    for batch in examples.chunks(TEXTS_AT_ONCE) {
        for one in stored(persist, batch, whole_call).await? {
            let example = one.id;
            if let Some(text) = exact_text(persist, one).await? {
                texts.insert(example, text);
            }
        }
    }
    Ok(texts)
}

fn only<'a>(mut keys: impl Iterator<Item = &'a String>) -> Option<&'a String> {
    keys.next().filter(|_| keys.next().is_none())
}

pub(super) fn about_its_question(mut ask: Value, axis: &str) -> Option<Value> {
    let fits = |key: &String| axis == EVERY_AXIS || axis_of(key) == axis;
    let asked = ask.get("questions")?.as_object()?;
    let key = match ask.get(THIS_QUESTION).and_then(Value::as_str) {
        Some(named) => only(asked.keys().filter(|key| *key == named && fits(key))),
        None => only(asked.keys().filter(|key| fits(key))),
    };
    let key = key?.clone();
    ask[THIS_QUESTION] = key.into();
    Some(ask)
}
