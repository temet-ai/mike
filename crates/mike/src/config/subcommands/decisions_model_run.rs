use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Args, ValueEnum};
use serde_json::{Value, json};

use crate::config::CliOverrides;
use crate::store::persistence::PersistHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Went {
    Live,
    Kept,
    Failed,
}

impl Went {
    fn as_str(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Kept => "kept",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, Args)]
pub struct DecisionsModelRunArgs {
    #[arg(long, help = "Where the training left its figures.")]
    pub folder: PathBuf,
    #[arg(long, required_unless_present = "failed")]
    pub name: Option<String>,
    #[arg(long, value_enum, default_value = "failed")]
    pub went: Went,
    #[arg(long, help = "Why the training ended without a model.")]
    pub failed: Option<String>,
}

#[derive(Debug, PartialEq)]
struct Figures {
    examples: Value,
    scores: Value,
    questions: Value,
    started_at: Option<chrono::DateTime<chrono::Utc>>,
}

fn json_in(folder: &Path, file: &str, otherwise: Value) -> Result<Value> {
    match std::fs::read_to_string(folder.join(file)) {
        Ok(text) => serde_json::from_str(&text).with_context(|| format!("reading {file}")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(otherwise),
        Err(error) => Err(error).with_context(|| format!("reading {file}")),
    }
}

fn figures(folder: &Path) -> Result<Figures> {
    let started = std::fs::read_to_string(folder.join("going")).ok();
    Ok(Figures {
        examples: json_in(folder, "examples.json", json!({}))?,
        scores: json_in(folder, "scores.json", json!({}))?,
        questions: json_in(folder, "questions.json", json!([]))?,
        started_at: started.and_then(|at| at.trim().parse().ok()),
    })
}

async fn record(persist: &PersistHandle, args: &DecisionsModelRunArgs) -> Result<i64> {
    let found = figures(&args.folder)?;
    crate::metrics::time_db("record_model_run", async {
        Ok(sqlx::query_scalar(
            "INSERT INTO decisions.model_runs
                    (name, went, why, examples, scores, questions, started_at, machine_uuid)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             RETURNING id",
        )
        .bind(&args.name)
        .bind(args.went.as_str())
        .bind(&args.failed)
        .bind(found.examples)
        .bind(found.scores)
        .bind(found.questions)
        .bind(found.started_at)
        .bind(persist.host_machine())
        .fetch_one(persist.pool())
        .await?)
    })
    .await
}

pub async fn run(args: DecisionsModelRunArgs, cli: CliOverrides) -> Result<()> {
    let persist = super::eval::connect(cli, true).await?;
    let id = record(&persist, &args).await?;
    println!("recorded training {id} of the decision model");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::persistence::test_support::TestDb;

    #[test]
    fn figures_of_a_training_that_stopped_early_are_empty() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let found = figures(folder.path())?;
        assert_eq!((found.examples, found.scores), (json!({}), json!({})));
        assert_eq!((found.questions, found.started_at), (json!([]), None));
        std::fs::write(folder.path().join("scores.json"), "{")?;
        assert!(figures(folder.path()).is_err());
        Ok(())
    }

    #[tokio::test]
    async fn a_training_is_recorded_with_its_scores() -> Result<()> {
        let Some(factory) = TestDb::bootstrap().await? else {
            return Ok(());
        };
        let db = factory.acquire().await?;
        let persist = db.persist().await?;
        let folder = tempfile::tempdir()?;
        let scores = json!({"after_test": {"right": 12, "cases": 20, "always_the_same": 9}});
        std::fs::write(folder.path().join("scores.json"), scores.to_string())?;
        std::fs::write(folder.path().join("going"), "2026-12-30T20:05:00Z\n")?;
        let args = DecisionsModelRunArgs {
            folder: folder.path().to_owned(),
            name: Some("a-model-1".to_owned()),
            went: Went::Live,
            failed: None,
        };
        let id = record(&persist, &args).await?;
        let stored: (String, Value, bool) = sqlx::query_as(
            "SELECT went, scores, started_at = '2026-12-30T20:05:00Z' FROM decisions.model_runs WHERE id = $1",
        )
        .bind(id)
        .fetch_one(persist.pool())
        .await?;
        assert_eq!(stored, ("live".to_owned(), scores, true));
        db.cleanup().await
    }
}
