use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;

use serde_json::Value;

use super::text::digest_of_text;
use crate::store::persistence::{PersistError, PersistHandle};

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
    source: String,
    source_version: i32,
    source_key: String,
    ask_digest: Option<String>,
    ask: Option<Value>,
}

async fn stored(
    persist: &PersistHandle,
    example: i64,
    whole_call: bool,
) -> Result<Option<Stored>, PersistError> {
    crate::metrics::time_db("learning_text_of_example", async {
        Ok(sqlx::query_as(include_str!("sql/text_of_example.sql"))
            .bind(example)
            .bind(whole_call)
            .fetch_optional(persist.pool())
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

pub async fn text_of(
    persist: &PersistHandle,
    example: i64,
    whole_call: bool,
) -> Result<Option<Value>, PersistError> {
    let Some(mut stored) = stored(persist, example, whole_call).await? else {
        return Ok(None);
    };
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
