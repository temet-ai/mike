use std::io::{BufRead as _, Write as _};

use anyhow::Context as _;
use mike_lessons::lesson_cache::UseCalibration;
use mike_lessons::lesson_use::bands::{AtFloor, Band};
use mike_lessons::lesson_use::history::JudgedSupply;
use mike_lessons::lesson_use::{Refit, refit};

fn main() -> anyhow::Result<()> {
    let judged = read_supplies(std::io::stdin().lock())?;
    let mut out = std::io::stdout().lock();
    writeln!(out, "judged lesson supplies read: {}", judged.len())?;
    let Some(found) = refit(&judged, &UseCalibration::BUILT_IN) else {
        writeln!(out, "too few used supplies to fit")?;
        return Ok(());
    };
    report(&mut out, &found)
}

fn read_supplies(lines: impl std::io::BufRead) -> anyhow::Result<Vec<JudgedSupply>> {
    lines
        .lines()
        .enumerate()
        .map(|(at, line)| {
            serde_json::from_str(&line?).with_context(|| format!("line {} of stdin", at + 1))
        })
        .collect()
}

fn report(out: &mut impl std::io::Write, found: &Refit) -> anyhow::Result<()> {
    writeln!(
        out,
        "fitted on {} supplies, checked on the newest {}",
        found.train_rows, found.held_out_rows
    )?;
    writeln!(
        out,
        "log loss on the newest: {:.4} fitted, {:.4} built in; adopted: {}",
        found.held_out_log_loss, found.in_force_log_loss, found.adopted
    )?;
    writeln!(out, "weights: {}", serde_json::to_string(&found.weights)?)?;
    bands(out, "probability, every label", &found.bands.probability)?;
    bands(
        out,
        "probability, labels Jev did not write",
        &found.bands.probability_not_jev,
    )?;
    bands(out, "match score alone", &found.bands.score)?;
    at_floor(out, found.floor, &found.at_floor)
}

fn bands(out: &mut impl std::io::Write, title: &str, bands: &[Band]) -> anyhow::Result<()> {
    writeln!(out, "\nused per fifth by {title}:")?;
    for band in bands {
        writeln!(
            out,
            "  {:.3} to {:.3}: {} of {} ({:.1}%)",
            band.from,
            band.to,
            band.used,
            band.judged,
            percent(band.used, band.judged)
        )?;
    }
    Ok(())
}

fn at_floor(out: &mut impl std::io::Write, floor: f64, at: &AtFloor) -> anyhow::Result<()> {
    writeln!(out, "\nat a floor of {floor:.3} on the newest supplies:")?;
    writeln!(
        out,
        "  not_applicable: {} of {} ({:.1}%) before, {} of {} ({:.1}%) after",
        at.not_applicable,
        at.judged,
        percent(at.not_applicable, at.judged),
        at.passed_not_applicable,
        at.passed_judged,
        percent(at.passed_not_applicable, at.passed_judged)
    )?;
    writeln!(
        out,
        "  used and still supplied: {} of {} ({:.1}%)",
        at.passed_used,
        at.used,
        percent(at.passed_used, at.used)
    )?;
    Ok(())
}

fn percent(part: usize, whole: usize) -> f64 {
    100.0 * part as f64 / whole.max(1) as f64
}
