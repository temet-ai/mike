use std::io::{BufRead as _, BufWriter, Write as _};
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Args;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::llm::decisions::ours::reader::shape::Shaper;
use crate::llm::decisions::ours::reader::text::{Ask, Facts};

#[derive(Debug, Clone, Args)]
pub struct DecisionsReaderTextsArgs {
    #[arg(long, help = "The reader's tokenizer.json.")]
    pub tokenizer: PathBuf,
    #[arg(long, default_value_t = 512, help = "Tokens on a page.")]
    pub tokens: usize,
    #[arg(long, default_value_t = 50_281)]
    pub start: u32,
    #[arg(long, default_value_t = 50_282)]
    pub end: u32,
}

#[derive(Deserialize)]
struct Example {
    axis: String,
    state: Value,
    instructions: String,
    #[serde(default)]
    options: Vec<(String, String)>,
    #[serde(default)]
    with_question: bool,
    #[serde(default = "alone")]
    of: usize,
}

fn alone() -> usize {
    1
}

fn shaped(line: &str, shaper: &Shaper) -> Result<Value> {
    let example: Example = serde_json::from_str(line)?;
    let ask = Ask {
        axis: &example.axis,
        instructions: &example.instructions,
        options: &example.options,
        with_question: example.with_question,
    };
    let own = shaper.shape(&Facts::of(&example.state), &ask, example.of);
    let beside = vec![own.ids.len(); example.of.max(1)];
    let shared = own.facts.as_ref();
    let shared = shared.map_or_else(Vec::new, |facts| shaper.shared(facts, own.most, &beside));
    Ok(json!([shared, own.ids, own.marks, own.marked]))
}

pub fn run(args: &DecisionsReaderTextsArgs) -> Result<()> {
    let tokenizer = std::fs::read(&args.tokenizer)
        .with_context(|| format!("reading {}", args.tokenizer.display()))?;
    let shaper = Shaper::new(&tokenizer, args.tokens, (args.start, args.end));
    let shaper = shaper.map_err(anyhow::Error::msg)?;
    let mut out = BufWriter::new(std::io::stdout().lock());
    for (at, line) in std::io::stdin().lock().lines().enumerate() {
        let ids = shaped(&line?, &shaper).with_context(|| format!("line {}", at + 1))?;
        writeln!(out, "{ids}")?;
    }
    out.flush()?;
    Ok(())
}
