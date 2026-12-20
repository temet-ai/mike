use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;

use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::VerifierReplayArgs;
use crate::config::CliOverrides;
use crate::llm::OpenRouterClient;
use crate::steerer::fleet::replay::thread::{Walk, replay_threads};
use crate::steerer::fleet::replay::thread_report::{
    Difference, ThreadReport, recorded_side, summary,
};
use crate::steerer::fleet::replay::visits;
use crate::steerer::fleet::replay::written::{Compared, WrittenReplay, repeats};
use crate::steerer::fleet::{ReplaySteerer, VerifierInputBudget};
use crate::store::persistence::PersistHandle;

fn order(difference: &Difference) -> u64 {
    let mut hash = DefaultHasher::new();
    (difference.request_id, &difference.criterion, "order").hash(&mut hash);
    hash.finish()
}

fn blind(difference: &Difference) -> (Value, Value) {
    let order = order(difference);
    let id = format!("{order:016x}");
    let recorded_first = order.is_multiple_of(2);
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
    let fires = report
        .fires
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<Value>, _>>()?;
    write_lines(&out.with_extension("fires.jsonl"), &fires)?;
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

fn blind_verdicts(compared: &Compared) -> (Value, Value) {
    let mut sides = [
        ("today", &compared.today),
        ("saved", &compared.saved),
        ("continued", &compared.continued),
    ];
    let shift = usize::try_from(compared.request_id % 6).unwrap_or(0);
    sides.rotate_left(shift % 3);
    if shift >= 3 {
        sides.swap(0, 1);
    }
    let id = compared.request_id;
    let [a, b, c] = sides;
    let question = json!({
        "id": id, "session_id": compared.session_id, "turn_id": compared.turn_id,
        "a": a.1, "b": b.1, "c": c.1, "message": compared.message,
    });
    let key = json!({"id": id, "a": a.0, "b": b.0, "c": c.0, "forked": compared.forked});
    (question, key)
}

pub(super) async fn written(
    ph: &PersistHandle,
    args: &VerifierReplayArgs,
    cli: CliOverrides,
    (steerer, writer): (&ReplaySteerer, &OpenRouterClient),
    count: usize,
) -> Result<()> {
    let (Some(since), Some(until), Some(out)) = (args.since, args.until, &args.out) else {
        anyhow::bail!("--written needs --since, --until and --out");
    };
    let sessions = visits::load(ph, since, until).await?;
    let (jev, _) = super::decisions::read_only_client(cli, ph).await?;
    let replay = WrittenReplay {
        steerer,
        writer,
        budget: VerifierInputBudget::from_setting(&args.arm),
    };
    let mut done = Vec::new();
    for pair in repeats(&sessions) {
        if done.len() == count {
            break;
        }
        match replay.compare(&mut Walk::new(ph, &jev), pair).await {
            Ok(compared) => done.push(compared),
            Err(error) => eprintln!("skipped request {}: {error}", pair.0[pair.2].request_id),
        }
    }
    let (questions, keys): (Vec<Value>, Vec<Value>) = done.iter().map(blind_verdicts).unzip();
    write_lines(out, &questions)?;
    write_lines(&out.with_extension("key.jsonl"), &keys)?;
    let fired = |side: fn(&Compared) -> bool| done.iter().filter(|c| side(c)).count();
    println!(
        "{} repeat visits; fires: today {}, saved {}, continued {}; {} continued a conversation",
        done.len(),
        fired(|c| c.today.fires),
        fired(|c| c.saved.fires),
        fired(|c| c.continued.fires),
        fired(|c| c.forked),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steerer::checklist_point::Status;

    fn difference(request_id: i64) -> Difference {
        Difference {
            session_id: 1,
            request_id,
            turn_id: 2,
            criterion: "It ships.".to_owned(),
            their_words: None,
            turn_end: String::new(),
            trajectory: String::new(),
            recorded: (Status::Missing, 0.7),
            continued: (Status::Done, 0.9),
            settled: true,
        }
    }

    #[test]
    fn a_blind_question_names_no_side_and_its_key_does() {
        let mut first = std::collections::BTreeSet::new();
        for request in 0..40 {
            let (question, key) = blind(&difference(request));
            let text = question.to_string();
            for side in ["recorded", "continued", "settled", "0.9"] {
                assert!(!text.contains(side), "{side} in {text}");
            }
            let of_a = if question["a"] == "missing" {
                "recorded"
            } else {
                "continued"
            };
            assert_eq!(key["a"], of_a);
            assert_eq!(key["id"], question["id"]);
            first.insert(of_a);
        }
        assert_eq!(first.len(), 2, "the order must vary");
    }
}
