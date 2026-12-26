use std::collections::BTreeSet;
use std::io::{self, BufRead};

use anyhow::{Context, ensure};
use chrono::{DateTime, Utc};
use mike_base::llm::decisions::learning::case::{Evidence, Inputs, cases_of};
use mike_base::llm::decisions::learning::policy::Policy;
use mike_base::llm::decisions::learning::reading::Reader;
use mike_base::llm::decisions::learning::study::{Setting, study};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    id: i64,
    family: String,
    at: DateTime<Utc>,
    known: DateTime<Utc>,
    features: Value,
    target: String,
    path_rule: String,
}

fn offered(features: &Value) -> Option<Value> {
    match Inputs::of(features)? {
        Inputs::PerOption(options) => {
            let options: Vec<String> = options.into_keys().collect();
            Some(json!({"type": "choice", "options": options}))
        }
        Inputs::Plain(_) => None,
    }
}

impl From<Input> for Evidence {
    fn from(input: Input) -> Self {
        Self {
            id: input.id,
            item_key: format!("edit:{}", input.id),
            group_key: input.family,
            family: None,
            decided_at: input.at,
            known_at: input.known,
            offered: offered(&input.features),
            features: input.features,
            target: input.target,
            incumbent: Some(input.path_rule),
            replayed: None,
            answerer: None,
            writer: "session".to_owned(),
            source: "masked_editor".to_owned(),
            source_version: 1,
            role: "fit".to_owned(),
            whole_point: true,
            ask: None,
        }
    }
}

fn main() -> anyhow::Result<()> {
    let mut rows = Vec::new();
    let mut ids = BTreeSet::new();
    for line in io::stdin().lock().lines() {
        let input: Input = serde_json::from_str(&line?)?;
        ensure!(input.known >= input.at, "receipt before edit");
        ensure!(ids.insert(input.id), "duplicate receipt");
        ensure!(!input.family.is_empty(), "missing family");
        rows.push(Evidence::from(input));
    }
    let policy = Policy::default();
    let setting = Setting {
        policy: &policy,
        reader: Reader::OneAnswer,
        in_force: None,
        looks: 0,
    };
    let cases = cases_of(&rows, &BTreeSet::new());
    let result = study(&cases, &setting).context("no eligible cases")?;
    let report = json!({
        "population": "masked editor, offline only",
        "baseline": "exact path then folder then recency",
        "policy": policy,
        "manifest": result.manifest_digest,
        "artifact": result.model.map(|m| m.digest()),
        "windows": result.windows,
        "counts": result.counts,
        "metrics": result.metrics,
        "decision": result.decision,
        "reason": result.reason,
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
