use std::io::{self, Read};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

#[path = "reader_handoff/evaluate.rs"]
mod evaluate;
#[path = "reader_handoff/verified.rs"]
mod verified;

#[cfg(test)]
#[path = "reader_handoff/tests.rs"]
mod tests;

const MAX_BYTES: u64 = 64 * 1024 * 1024;

fn compare(input: impl Read, artifact: &str) -> Result<Value> {
    let mut bytes = Vec::new();
    input.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_BYTES, "comparison exceeds 64 MiB");
    let bundle = verified::read(&bytes, artifact)?;
    Ok(evaluate::report(&bundle))
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let artifact = args
        .next()
        .context("provide the expected artifact digest")?;
    ensure!(args.next().is_none(), "provide a single artifact digest");
    let report = compare(io::stdin().lock(), &artifact)?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
