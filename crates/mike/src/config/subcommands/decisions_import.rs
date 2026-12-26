use std::collections::HashSet;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use clap::{Args, ValueEnum};
use serde_json::{Value, json};

use super::decisions_replay::types_of;
use crate::config::CliOverrides;
use crate::llm::decisions::record::{
    Applied, CallResult, DecisionContext, DecisionMode, RecordInsert,
};
use crate::store::persistence::PersistHandle;

#[cfg(test)]
#[path = "decisions_import_tests.rs"]
mod decisions_import_tests;

const JEV_MODEL: &str = "typesafe/jev-1.14-20261014";

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ReplayKind {
    Seat,
    Replay,
}

#[derive(Debug, Clone, Args)]
pub struct DecisionsImportArgs {
    #[arg(long, value_enum)]
    pub kind: ReplayKind,
    pub file: PathBuf,
}

#[derive(Debug)]
struct Imported {
    point: &'static str,
    question_set: &'static str,
    created_at: DateTime<Utc>,
    questions: Value,
    digest: Option<String>,
    answers: Option<Value>,
    cost_usd: Option<f64>,
    label: Option<(String, &'static str)>,
    source_ref: String,
    model: String,
    latency_ms: Option<i32>,
    composed: Option<Value>,
}

fn seat_row(index: usize, row: &Value) -> Imported {
    let answers = row["jev"].as_str().map(|choice| {
        json!({"spent_on": {"type": "choice", "choice": choice, "confidence": row["confidence"]}})
    });
    Imported {
        point: "effort_split",
        question_set: "fleet_seat_step_replay_2026_11_13",
        created_at: row["at"]
            .as_str()
            .and_then(|t| t.parse().ok())
            .unwrap_or_else(Utc::now),
        questions: json!({"spent_on": {"type": "choice"}}),
        digest: None,
        answers,
        cost_usd: None,
        label: row["rule"]
            .as_str()
            .map(|l| (l.to_owned(), "tool_name_rule")),
        source_ref: format!(
            "jev_seat_replay:{}:{}",
            row["task"].as_str().unwrap_or("?"),
            index
        ),
        model: JEV_MODEL.to_owned(),
        latency_ms: None,
        composed: None,
    }
}

async fn store(persist: &PersistHandle, row: &Imported) -> Result<i64> {
    let request = json!({"model": row.model, "digest": row.digest, "questions": row.questions});
    let result = CallResult {
        outcome: if row.answers.is_some() {
            "ok"
        } else {
            "transport_error"
        },
        error: row
            .answers
            .is_none()
            .then(|| "the replay recorded no answer".to_owned()),
        answers: row.answers.clone(),
        served_model: Some(row.model.clone()),
        cost_usd: row.cost_usd,
        latency_ms: row.latency_ms,
        ..CallResult::default()
    };
    let mut context = DecisionContext::new(row.point, DecisionMode::Replay, row.question_set);
    context.source_ref = Some(row.source_ref.clone());
    let id = crate::llm::decisions::store(persist)
        .insert_decision_record(RecordInsert {
            context: &context,
            model_requested: &row.model,
            state: &json!({}),
            questions: &row.questions,
            request_body: &request,
            result: &result,
            created_at: Some(row.created_at),
        })
        .await?;
    if let Some(composed) = &row.composed {
        let applied = Applied {
            composed: composed.clone(),
            applied: "none",
            fail_open: row.answers.is_none(),
        };
        crate::llm::decisions::store(persist)
            .mark_decision_applied(id, &applied, None)
            .await?;
    }
    if let Some((label, source)) = &row.label {
        crate::llm::decisions::store(persist)
            .insert_decision_outcome(id, label, source, &json!({"source_ref": row.source_ref}))
            .await?;
    }
    Ok(id)
}

fn replay_row(line: usize, row: &Value) -> Result<Imported> {
    let point = row["point"].as_str().unwrap_or("");
    let question_set = row["question_set"].as_str().unwrap_or("");
    let known = match super::decisions_replay::known_point(point, question_set) {
        Ok(known) => known,
        Err(why) => bail!("line {line}: {why}"),
    };
    if row["schema"] != super::decisions_replay::SCHEMA {
        bail!(
            "line {line}: schema is not {}",
            super::decisions_replay::SCHEMA
        );
    }
    let outcome = &row["outcome"];
    Ok(Imported {
        point: known.point,
        question_set: known.question_set,
        created_at: row["asked_at"]
            .as_str()
            .and_then(|t| t.parse().ok())
            .unwrap_or_else(Utc::now),
        questions: types_of(&row["request"]["questions"]),
        digest: row["request"]["digest"].as_str().map(str::to_owned),
        answers: (!row["answers"].is_null()).then(|| row["answers"].clone()),
        cost_usd: row["cost_usd"].as_f64(),
        label: outcome["label"]
            .as_str()
            .map(|label| (label.to_owned(), known.outcome_source)),
        source_ref: row["source_ref"].as_str().unwrap_or("").to_owned(),
        model: row["request"]["model"]
            .as_str()
            .unwrap_or(JEV_MODEL)
            .to_owned(),
        latency_ms: row["latency_ms"]
            .as_i64()
            .and_then(|l| i32::try_from(l).ok()),
        composed: (!row["composed"].is_null()).then(|| row["composed"].clone()),
    })
}

fn import_rows(kind: ReplayKind, rows: &[Value]) -> Result<Vec<Imported>> {
    rows.iter()
        .enumerate()
        .map(|(i, r)| match kind {
            ReplayKind::Seat => Ok(seat_row(i, r)),
            ReplayKind::Replay => replay_row(i + 1, r),
        })
        .collect()
}

pub async fn run(args: DecisionsImportArgs, cli: CliOverrides) -> Result<()> {
    let text = std::fs::read_to_string(&args.file)
        .with_context(|| format!("reading {}", args.file.display()))?;
    let rows: Vec<Value> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()
        .context("each line must be one JSON object")?;
    if rows.is_empty() {
        bail!("{} has no rows", args.file.display());
    }
    let imported = import_rows(args.kind, &rows)?;
    let persist = super::eval::connect(cli, true).await?;
    let prefix = match args.kind {
        ReplayKind::Seat => "jev_seat_replay:",
        ReplayKind::Replay => "decisions_replay:",
    };
    let existing: HashSet<String> = crate::llm::decisions::store(&persist)
        .decision_source_refs(prefix)
        .await?
        .into_iter()
        .collect();
    let mut added = 0;
    for row in imported
        .iter()
        .filter(|r| !existing.contains(&r.source_ref))
    {
        store(&persist, row).await?;
        added += 1;
    }
    println!(
        "imported {added} of {} rows ({} were already recorded)",
        imported.len(),
        imported.len() - added
    );
    Ok(())
}
