use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::Args;
use serde::Deserialize;

use super::decisions_replay::Output;
use crate::config::CliOverrides;
use crate::llm::decisions::calls::CallsOf;

#[derive(Debug, Clone, Args)]
pub struct DecisionsCallsArgs {
    #[arg(long, default_value_t = 14, help = "Calls of the last so many days.")]
    pub days: i64,
    #[arg(
        long,
        default_value_t = 200,
        help = "The newest so many of each point."
    )]
    pub each: i64,
    #[arg(
        long,
        help = "Also the calls this file names, however old: JSON lines with a `record`."
    )]
    pub and: Option<PathBuf>,
    #[arg(long, help = "One JSON line per call. Outside a git repository.")]
    pub out: PathBuf,
}

#[derive(Deserialize)]
struct Named {
    record: i64,
}

fn named_in(path: &Path) -> Result<Vec<i64>> {
    let text = match std::fs::read_to_string(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        text => text.with_context(|| format!("reading {}", path.display()))?,
    };
    let named = text.lines().map(serde_json::from_str::<Named>);
    named
        .map(|named| Ok(named?.record))
        .collect::<Result<_>>()
        .with_context(|| format!("the records in {}", path.display()))
}

pub async fn run(args: DecisionsCallsArgs, cli: CliOverrides) -> Result<()> {
    let out = Output::at(&args.out, true)?;
    let and_these = args.and.as_deref().map(named_in).transpose()?;
    let persist = super::eval::connect(cli, false).await?;
    let of = CallsOf {
        since: chrono::Utc::now() - chrono::Duration::days(args.days),
        newest_of_each_point: args.each,
        and_these: &and_these.unwrap_or_default(),
    };
    let store = crate::llm::decisions::store(&persist);
    let calls = store.calls_with_text(&of).await?;
    out.write(&calls.rows)?;
    eprintln!(
        "{} calls written, {} left out because their text may not be used",
        calls.rows.len(),
        calls.left_out
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_are_read_from_a_file_that_may_be_missing() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("taught.jsonl");
        assert!(named_in(&file)?.is_empty());
        std::fs::write(&file, "{\"record\": 7, \"answers\": {}}\n{\"record\": 9}\n")?;
        assert_eq!(named_in(&file)?, [7, 9]);
        std::fs::write(&file, "{}")?;
        assert!(named_in(&file).is_err());
        Ok(())
    }
}
