use serde_json::Value;
use sqlx::PgConnection;

use super::example::{ExampleKey, NewExample, SyncScope, Synced, checked};
use super::text::KEPT_DAYS;
use crate::llm::decisions::DecisionStore;
use crate::store::persistence::{PersistError, PersistHandle};

const UPSERT_WHAT_STANDS: &str = concat!(
    include_str!("sql/upsert_origins.sql"),
    include_str!("sql/origins_now.sql"),
    include_str!("sql/upsert_examples.sql"),
);

const WITHDRAW_WHAT_NO_LONGER_STANDS: &str = concat!(
    include_str!("sql/withdraw_origins.sql"),
    include_str!("sql/origins_now.sql"),
    include_str!("sql/withdraw_what_no_longer_stands.sql"),
);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, sqlx::FromRow)]
pub struct Asked {
    pub point: String,
    pub variant: String,
    pub axis: String,
}

pub async fn questions(persist: &PersistHandle) -> Result<Vec<Asked>, PersistError> {
    crate::metrics::time_db("learning_questions", async {
        Ok(sqlx::query_as(include_str!("sql/questions.sql"))
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

pub async fn upsert_examples(
    persist: &PersistHandle,
    examples: &[NewExample],
) -> Result<Synced, PersistError> {
    checked(examples)?;
    crate::metrics::time_db("learning_upsert_examples", async move {
        let mut tx = persist.pool().begin().await?;
        for (point, source) in origins(examples) {
            one_writer(&mut tx, point, source).await?;
        }
        let synced = upserted(&mut tx, examples).await?;
        tx.commit().await?;
        Ok(synced)
    })
    .await
}

pub async fn withdraw_examples(
    persist: &PersistHandle,
    keys: &[ExampleKey],
) -> Result<u64, PersistError> {
    crate::metrics::time_db("learning_withdraw_examples", async move {
        let mut tx = persist.pool().begin().await?;
        let withdrawn = withdrawn(&mut tx, keys).await?;
        tx.commit().await?;
        Ok(withdrawn)
    })
    .await
}

fn origins(examples: &[NewExample]) -> std::collections::BTreeSet<(&str, &str)> {
    examples
        .iter()
        .map(|example| (example.point.as_str(), example.source.as_str()))
        .collect()
}

async fn one_writer(
    connection: &mut PgConnection,
    point: &str,
    source: &str,
) -> Result<(), PersistError> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("mike:learning_examples:{point}:{source}"))
        .execute(connection)
        .await?;
    Ok(())
}

async fn upserted(
    connection: &mut PgConnection,
    examples: &[NewExample],
) -> Result<Synced, PersistError> {
    let stored: Vec<Value> = examples
        .iter()
        .map(NewExample::as_stored)
        .collect::<Result<_, _>>()?;
    let (added, revised, refused): (i64, i64, i64) = sqlx::query_as(UPSERT_WHAT_STANDS)
        .bind(Value::Array(stored))
        .bind(KEPT_DAYS)
        .fetch_one(&mut *connection)
        .await?;
    erase_texts(connection).await?;
    let (added, revised) = (added.unsigned_abs(), revised.unsigned_abs());
    let refused = refused.unsigned_abs();
    warn_when_most_were_refused(examples, refused);
    Ok(Synced {
        added,
        revised,
        withdrawn: 0,
        unchanged: examples.len() as u64 - added - revised - refused,
        refused,
    })
}

fn warn_when_most_were_refused(examples: &[NewExample], refused: u64) {
    let given = examples.len() as u64;
    if let Some(one) = examples.first().filter(|_| refused * 2 > given) {
        tracing::warn!(
            point = one.point,
            source = one.source,
            given,
            refused,
            "learning: most examples were refused, because a row they came from is gone, changed or left out"
        );
    }
}

async fn erase_texts(connection: &mut PgConnection) -> Result<(), PersistError> {
    sqlx::query(include_str!("sql/erase_texts.sql"))
        .execute(connection)
        .await?;
    Ok(())
}

async fn leave_nothing_of(
    connection: &mut PgConnection,
    withdrawn: &[i64],
) -> Result<(), PersistError> {
    if !withdrawn.is_empty() {
        sqlx::query(include_str!("sql/empty_their_numbers.sql"))
            .bind(withdrawn)
            .execute(&mut *connection)
            .await?;
    }
    erase_texts(connection).await
}

pub async fn withdraw_what_no_longer_stands(
    persist: &PersistHandle,
    asked: &Asked,
) -> Result<usize, PersistError> {
    crate::metrics::time_db("learning_withdraw_what_no_longer_stands", async move {
        let mut tx = persist.pool().begin().await?;
        let gone: Vec<i64> = sqlx::query_scalar(WITHDRAW_WHAT_NO_LONGER_STANDS)
            .bind(&asked.point)
            .bind(&asked.variant)
            .bind(&asked.axis)
            .fetch_all(&mut *tx)
            .await?;
        leave_nothing_of(&mut tx, &gone).await?;
        tx.commit().await?;
        Ok(gone.len())
    })
    .await
}

async fn withdrawn(
    connection: &mut PgConnection,
    keys: &[ExampleKey],
) -> Result<u64, PersistError> {
    let gone: Vec<i64> = sqlx::query_scalar(include_str!("sql/withdraw_examples.sql"))
        .bind(serde_json::to_value(keys)?)
        .fetch_all(&mut *connection)
        .await?;
    leave_nothing_of(connection, &gone).await?;
    Ok(gone.len() as u64)
}

async fn no_longer_given(
    connection: &mut PgConnection,
    scope: &SyncScope,
    examples: &[NewExample],
) -> Result<Vec<ExampleKey>, PersistError> {
    let given: Vec<Value> = examples
        .iter()
        .map(|e| {
            serde_json::json!({
                "variant": e.variant, "axis": e.axis,
                "item_key": e.item_key, "source_key": e.source_key,
            })
        })
        .collect();
    let gone: Vec<(String, String, String, String)> =
        sqlx::query_as(include_str!("sql/examples_no_longer_given.sql"))
            .bind(&scope.point)
            .bind(&scope.source)
            .bind(scope.since)
            .bind(Value::Array(given))
            .bind(scope.source_version)
            .fetch_all(connection)
            .await?;
    Ok(gone
        .into_iter()
        .map(|(variant, axis, item_key, source_key)| ExampleKey {
            point: scope.point.clone(),
            variant,
            axis,
            item_key,
            source: scope.source.clone(),
            source_version: scope.source_version,
            source_key,
        })
        .collect())
}

impl DecisionStore<'_> {
    pub async fn sync_learning_examples(
        &self,
        scope: &SyncScope,
        examples: &[NewExample],
    ) -> Result<Synced, PersistError> {
        checked(examples)?;
        let belongs = |e: &&NewExample| {
            (&e.point, &e.source, e.source_version)
                == (&scope.point, &scope.source, scope.source_version)
        };
        if let Some(stranger) = examples.iter().find(|e| !belongs(e)) {
            return Err(PersistError::DataInvariant(format!(
                "a learning example of {}/{} v{} was given to the sync of {}/{} v{}",
                stranger.point,
                stranger.source,
                stranger.source_version,
                scope.point,
                scope.source,
                scope.source_version
            )));
        }
        crate::metrics::time_db("sync_learning_examples", async move {
            let mut tx = self.0.pool().begin().await?;
            one_writer(&mut tx, &scope.point, &scope.source).await?;
            let mut synced = upserted(&mut tx, examples).await?;
            let gone = no_longer_given(&mut tx, scope, examples).await?;
            synced.withdrawn = withdrawn(&mut tx, &gone).await?;
            tx.commit().await?;
            Ok(synced)
        })
        .await
    }
}
