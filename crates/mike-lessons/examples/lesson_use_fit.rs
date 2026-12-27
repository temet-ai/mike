use std::io::Write as _;
use std::path::Path;

use anyhow::Context as _;
use chrono::{DateTime, Utc};
use mike_lessons::lesson_use::evidence::{Basis, Evidence};
use mike_lessons::lesson_use::examples::{examples, manifest, records_at};
use mike_lessons::lesson_use::research::study;
use mike_lessons::lesson_use::{Outcome, refit};
use serde::de::DeserializeOwned;
use serde_json::json;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (research, args): (Vec<String>, Vec<String>) =
        args.into_iter().partition(|arg| arg == "--research");
    let [folder, known_at] = args.as_slice() else {
        anyhow::bail!(
            "usage: lesson_use_fit <folder with supplies, receipts, rewrites and, where there are any, kept_back .jsonl> <known at> [--research]"
        );
    };
    let folder = Path::new(folder);
    let known_at: DateTime<Utc> = known_at.parse().context("the time the replay knows")?;
    let evidence = Evidence {
        supplies: lines(&folder.join("supplies.jsonl"))?,
        receipts: lines(&folder.join("receipts.jsonl"))?,
        kept_back: lines_if_there(&folder.join("kept_back.jsonl"))?,
        rewrites: lines(&folder.join("rewrites.jsonl"))?,
        left_out: Vec::new(),
        basis: Basis::default(),
    };
    let first = examples(&evidence, known_at);
    let second = examples(&evidence, known_at);
    let mut out = std::io::stdout().lock();
    let live = records_at(&evidence, known_at);
    let summary = json!({
        "supplies": evidence.supplies.len(),
        "receipts": evidence.receipts.len(),
        "kept_back": evidence.kept_back.len(),
        "examples": first.len(),
        "manifest": manifest(&first),
        "same_again": manifest(&first) == manifest(&second),
        "lessons_with_a_record": live.len(),
        "warm_lessons": live.iter().filter(|lesson| lesson.record.is_warm()).count(),
    });
    writeln!(out, "{}", serde_json::to_string_pretty(&summary)?)?;
    if !research.is_empty() {
        writeln!(out, "{}", serde_json::to_string_pretty(&study(&first))?)?;
    }
    let result = match refit(&first, &[], known_at) {
        Outcome::Fitted(refit) => json!({
            "decision": refit.decision,
            "reason": refit.reason,
            "model": refit.model,
            "report": refit.report,
        }),
        Outcome::TooLittle(why) => json!({ "decision": "too_little", "why": why }),
    };
    writeln!(out, "{}", serde_json::to_string_pretty(&result)?)?;
    Ok(())
}

fn lines_if_there<T: DeserializeOwned>(path: &Path) -> anyhow::Result<Vec<T>> {
    if path.exists() {
        lines(path)
    } else {
        Ok(Vec::new())
    }
}

fn lines<T: DeserializeOwned>(path: &Path) -> anyhow::Result<Vec<T>> {
    let text = std::fs::read_to_string(path).with_context(|| path.display().to_string())?;
    text.lines()
        .enumerate()
        .map(|(at, line)| {
            serde_json::from_str(line).with_context(|| format!("{}:{}", path.display(), at + 1))
        })
        .collect()
}
