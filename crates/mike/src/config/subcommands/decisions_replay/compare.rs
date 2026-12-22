use std::collections::HashMap;

use anyhow::Result;
use chrono::{DateTime, Utc};
use clap::Args;

use super::jev::{Jev, LiveJev, Reply};
use super::point::ReplayPoint as _;
use super::turn_judge::{self, Agreement, Ready, TurnJudge};
use crate::config::CliOverrides;
use crate::llm::decisions::DecisionRequest;
use crate::llm::decisions::point::Asked;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::decisions_replay::JudgeTexts;
use crate::store::persistence::web_repo::WebPersist as _;

const FAILURES_IN_A_ROW: usize = 10;

#[derive(Debug, Clone, Args)]
pub struct CompareTextsArgs {
    #[arg(long)]
    pub limit: Option<i64>,
    #[arg(long)]
    pub since: Option<DateTime<Utc>>,
    #[arg(long, help = "Count the turns and calls, and ask nothing")]
    pub dry_run: bool,
}

pub(super) struct Pair {
    pub ready: Ready,
    pub texts: JudgeTexts,
}

#[derive(Debug, Default)]
pub(super) struct Loaded {
    pub pairs: Vec<Pair>,
    pub unusable: usize,
    pub without_text: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Tally {
    pub turns: usize,
    pub before: usize,
    pub after: usize,
    pub gained: usize,
    pub lost: usize,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Report {
    pub turns: usize,
    pub changed: usize,
    pub calls: usize,
    pub unanswered: usize,
    pub cost_usd: f64,
    pub stopped: bool,
    pub both: Tally,
    pub reaction: Tally,
    pub delivery: Tally,
}

impl std::fmt::Debug for Pair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pair")
            .field("turn_id", &self.texts.turn_id)
            .finish_non_exhaustive()
    }
}

impl Tally {
    fn add(&mut self, before: bool, after: bool) {
        self.turns += 1;
        self.before += usize::from(before);
        self.after += usize::from(after);
        self.gained += usize::from(after && !before);
        self.lost += usize::from(before && !after);
    }

    fn add_labelled(&mut self, before: Option<bool>, after: Option<bool>) {
        if let (Some(before), Some(after)) = (before, after) {
            self.add(before, after);
        }
    }
}

enum Said {
    Verdict(Agreement),
    Nothing,
    Stop,
}

pub(super) async fn load(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    limit: i64,
) -> Result<Loaded> {
    let (ready, unusable) = turn_judge::load(persist, since, limit).await?;
    let ids: Vec<i64> = ready.iter().map(|r| r.item.turn_id).collect();
    let mut texts: HashMap<i64, JudgeTexts> = persist
        .web()
        .judge_texts(&ids)
        .await?
        .into_iter()
        .map(|text| (text.turn_id, text))
        .collect();
    let labelled = ready.len();
    let pairs: Vec<Pair> = ready
        .into_iter()
        .filter_map(|ready| {
            let texts = texts.remove(&ready.item.turn_id)?;
            Some(Pair { ready, texts })
        })
        .collect();
    Ok(Loaded {
        without_text: labelled - pairs.len(),
        pairs,
        unusable,
    })
}

fn request(pair: &mut Pair, text: &str, model: &str) -> DecisionRequest {
    text.clone_into(&mut pair.ready.context.final_assistant_text);
    let prepared = TurnJudge::prepare(&pair.ready);
    DecisionRequest {
        model: model.to_owned(),
        state: prepared.state,
        questions: prepared.questions,
    }
}

fn requests(pair: &mut Pair, model: &str) -> (DecisionRequest, DecisionRequest) {
    let texts = pair.texts.clone();
    (
        request(pair, &texts.run_together, model),
        request(pair, &texts.apart, model),
    )
}

async fn verdict(
    pair: &Pair,
    request: &DecisionRequest,
    jev: &impl Jev,
    report: &mut Report,
) -> Said {
    report.calls += 1;
    match jev.ask(request).await {
        Reply::Answered {
            answers, cost_usd, ..
        } => {
            report.cost_usd += cost_usd.unwrap_or(0.0);
            turn_judge::agreement(&pair.ready, &Asked::answered(answers))
                .map_or(Said::Nothing, Said::Verdict)
        }
        Reply::Failed(_) => Said::Nothing,
        Reply::Stop(_) => Said::Stop,
    }
}

pub(super) async fn compare(pairs: &mut [Pair], jev: &impl Jev) -> Report {
    let mut report = Report::default();
    let mut failures = 0;
    for pair in pairs {
        let (before, after) = requests(pair, jev.model());
        let changed = before.state != after.state;
        let first = verdict(pair, &before, jev, &mut report).await;
        let second = match (&first, changed) {
            (Said::Verdict(agreement), false) => Said::Verdict(*agreement),
            (Said::Verdict(_), true) => verdict(pair, &after, jev, &mut report).await,
            _ => Said::Nothing,
        };
        if matches!(first, Said::Stop) || matches!(second, Said::Stop) {
            report.stopped = true;
            return report;
        }
        let (Said::Verdict(before), Said::Verdict(after)) = (first, second) else {
            report.unanswered += 1;
            failures += 1;
            if failures >= FAILURES_IN_A_ROW {
                report.stopped = true;
                return report;
            }
            continue;
        };
        failures = 0;
        report.turns += 1;
        report.changed += usize::from(changed);
        report.both.add(before.both(), after.both());
        report
            .reaction
            .add_labelled(before.reaction, after.reaction);
        report
            .delivery
            .add_labelled(before.delivery, after.delivery);
    }
    report
}

pub(super) fn calls_needed(pairs: &mut [Pair]) -> usize {
    pairs
        .iter_mut()
        .map(|pair| {
            let (before, after) = requests(pair, "");
            1 + usize::from(before.state != after.state)
        })
        .sum()
}

fn line(name: &str, tally: &Tally) -> String {
    let share = |right: usize| {
        if tally.turns == 0 {
            return "n/a".to_owned();
        }
        format!("{:.3}", right as f64 / tally.turns as f64)
    };
    format!(
        "  {name:12} turns {:5}  run together {:>6}  blocks apart {:>6}  became right {:4}  became wrong {:4}",
        tally.turns,
        share(tally.before),
        share(tally.after),
        tally.gained,
        tally.lost
    )
}

pub(super) fn lines(report: &Report) -> Vec<String> {
    let mut out = vec![format!(
        "{} turns judged with both texts, {} where the judge reads something else; {} calls, {} turns without an answer, ${:.4}",
        report.turns, report.changed, report.calls, report.unanswered, report.cost_usd
    )];
    if report.stopped {
        out.push(
            "stopped early: the model service refused, or ten turns in a row failed".to_owned(),
        );
    }
    out.push("agreement with the hand labels:".to_owned());
    out.push(line("both labels", &report.both));
    out.push(line("reaction", &report.reaction));
    out.push(line("delivery", &report.delivery));
    out
}

pub(in crate::config::subcommands) async fn run(
    args: CompareTextsArgs,
    cli: CliOverrides,
) -> Result<()> {
    let persist = super::super::eval::connect(cli.clone(), false).await?;
    let mut loaded = load(
        &persist,
        args.since.unwrap_or(DateTime::<Utc>::UNIX_EPOCH),
        args.limit.unwrap_or(i64::MAX),
    )
    .await?;
    println!(
        "{} hand-labelled turns, {} left out (not a person's turn, or no turn facts), {} without captured text",
        loaded.pairs.len() + loaded.unusable + loaded.without_text,
        loaded.unusable,
        loaded.without_text
    );
    if args.dry_run {
        println!(
            "{} turns to judge, {} calls",
            loaded.pairs.len(),
            calls_needed(&mut loaded.pairs)
        );
        return Ok(());
    }
    let jev = LiveJev::connect(cli, &persist).await?;
    let report = compare(&mut loaded.pairs, &jev).await;
    for line in lines(&report) {
        println!("{line}");
    }
    Ok(())
}
