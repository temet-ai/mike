use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;

use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::VerifierReplayArgs;
use crate::config::CliOverrides;
use crate::steerer::fleet::replay::thread::{
    Difference, ThreadReport, recorded_side, replay_threads, summary,
};
use crate::steerer::fleet::replay::visits;
use crate::store::persistence::PersistHandle;

fn order(difference: &Difference) -> u64 {
    let mut hash = DefaultHasher::new();
    (difference.request_id, &difference.criterion, "order").hash(&mut hash);
    hash.finish()
}

fn blind(difference: &Difference) -> (Value, Value) {
    let order = order(difference);
    let id = format!("{order:016x}");
    let recorded_first = order % 2 == 0;
    let (a, b) = if recorded_first {
        (difference.recorded.0, difference.continued.0)
    } else {
        (difference.continued.0, difference.recorded.0)
    };
    let question = json!({
        "id": id, "session_id": difference.session_id, "turn_id": difference.turn_id,
        "request_id": difference.request_id, "criterion": difference.criterion,
        "their_words": difference.their_words, "a": a, "b": b,
        "turn_end": difference.turn_end, "trajectory": difference.trajectory,
    });
    let key = json!({
        "id": id, "a": if recorded_first { "recorded" } else { "continued" },
        "recorded": difference.recorded, "continued": difference.continued,
        "settled": difference.settled,
    });
    (question, key)
}

fn write_lines(path: &Path, lines: &[Value]) -> Result<()> {
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(path, text).with_context(|| format!("could not write {}", path.display()))
}

fn write_differences(out: &Path, report: &ThreadReport) -> Result<()> {
    let mut differences: Vec<&Difference> = report.differences.iter().collect();
    differences.sort_by_key(|difference| order(difference));
    let (questions, keys): (Vec<Value>, Vec<Value>) = differences.into_iter().map(blind).unzip();
    write_lines(out, &questions)?;
    write_lines(&out.with_extension("key.jsonl"), &keys)
}

pub(super) async fn run(
    ph: &PersistHandle,
    args: &VerifierReplayArgs,
    cli: CliOverrides,
) -> Result<()> {
    let (Some(since), Some(until), Some(out)) = (args.since, args.until, &args.out) else {
        anyhow::bail!("--thread needs --since, --until and --out");
    };
    let sessions = visits::load(ph, since, until).await?;
    let report = if args.execute {
        let (jev, _) = super::decisions::read_only_client(cli, ph).await?;
        replay_threads(ph, &jev, &sessions, args.max_usd).await
    } else {
        let mut report = ThreadReport::default();
        for visits in &sessions {
            recorded_side(visits, &mut report);
        }
        report
    };
    write_differences(out, &report)?;
    let printed = json!({
        "sessions": sessions.len(),
        "recorded": summary(&report.recorded),
        "continued": summary(&report.continued),
        "earlier_portions": report.earlier_portions,
        "failed": report.failed,
        "differences": report.differences.len(),
        "done_by_probability": { "from": [0.0, 0.6, 0.7, 0.8, 0.9], "bands": report.bands },
    });
    println!("{}", serde_json::to_string_pretty(&printed)?);
    Ok(())
}
