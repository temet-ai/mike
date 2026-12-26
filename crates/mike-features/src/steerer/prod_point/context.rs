use std::sync::LazyLock;

use regex::Regex;

use crate::store::persistence::PersistHandle;

static LISTED: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*(\d+[.)]|[a-eA-E][.)]|[-*])\s+\S").ok());
static EITHER_OR: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)\bor\b[^.?!\n]{1,120}\?").ok());

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct Context {
    pub has_picture: bool,
    pub interrupted: bool,
    pub checks_failed: i32,
    pub tool_errors: i64,
}

const SQL: &str = include_str!("context.sql");

pub async fn load(persist: &PersistHandle, operator_turn_id: Option<i64>) -> Context {
    let Some(turn) = operator_turn_id else {
        return Context::default();
    };
    crate::metrics::time_db("nudge_context", async {
        sqlx::query_as::<_, Context>(SQL)
            .bind(turn)
            .fetch_optional(persist.pool())
            .await
    })
    .await
    .map_err(|error| tracing::warn!(%error, turn, "nudge context could not be read"))
    .ok()
    .flatten()
    .unwrap_or_default()
}

pub fn offers_a_choice(reply_tail: Option<&str>) -> bool {
    let Some(tail) = reply_tail else {
        return false;
    };
    let listed = LISTED
        .as_ref()
        .is_some_and(|re| re.find_iter(tail).count() >= 2);
    let either = EITHER_OR.as_ref().is_some_and(|re| re.is_match(tail));
    either || (listed && tail.contains('?'))
}
