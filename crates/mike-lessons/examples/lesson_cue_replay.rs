use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, ensure};
use chrono::{DateTime, Days, NaiveDate, Utc};
use clap::Parser;
use futures::stream::{self, StreamExt as _, TryStreamExt as _};
use mike_lessons::analysis::embeddings::EmbeddingService;
use mike_lessons::store::persistence::PersistHandle;

use data::{Pair, Turn, TurnRequest};
use matcher::{Replay, Seen};

#[path = "lesson_cue_replay/covered.rs"]
mod covered;
#[path = "lesson_cue_replay/data.rs"]
mod data;
#[path = "lesson_cue_replay/matcher.rs"]
mod matcher;

const DATABASE_URL: &str = "LESSON_CUE_DATABASE_URL";
const TURNS_AT_ONCE: usize = 4;
const QUERIES: [&str; 4] = [
    "the last three prompts",
    "the latest tool step",
    "every step since the prompt",
    "prompts and latest step",
];
const SCORINGS: [&str; 2] = ["cosine and words", "words"];

#[derive(Parser)]
struct Args {
    #[arg(long)]
    pairs: PathBuf,
    #[arg(long)]
    unconfirmed: bool,
    #[arg(long)]
    candidates: bool,
    #[arg(long)]
    show: bool,
    #[arg(long)]
    supplied_since: Option<NaiveDate>,
    #[arg(long)]
    until: Option<NaiveDate>,
    #[arg(long, default_value_t = 30)]
    days: u64,
    #[arg(long, default_value_t = 60)]
    uncorrected: i64,
    #[arg(long)]
    words_only: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let url = std::env::var(DATABASE_URL).with_context(|| {
        format!("{DATABASE_URL} is not set; scripts/lesson-cue-replay/run sets it")
    })?;
    let persist = PersistHandle::connect_read_only(&url).await?;
    if args.candidates {
        return covered::print_candidates(&persist, window(&args)?, args.show).await;
    }
    if args.supplied_since.is_some() {
        let checked = data::read_pairs(&args.pairs)?;
        return covered::print_supplied(&persist, window(&args)?, &checked).await;
    }
    replay(&args, persist).await
}

async fn replayed(
    replay: &Arc<Replay>,
    work: Vec<(Turn, Vec<TurnRequest>, Option<i64>)>,
) -> anyhow::Result<Vec<Seen>> {
    stream::iter(work)
        .map(|(turn, requests, covering)| {
            let replay = Arc::clone(replay);
            tokio::spawn(async move { replay.turn(&turn, &requests, covering).await })
        })
        .buffer_unordered(TURNS_AT_ONCE)
        .map(|joined| joined?)
        .try_collect()
        .await
}

fn window(args: &Args) -> anyhow::Result<(DateTime<Utc>, DateTime<Utc>)> {
    let until = args.until.map_or_else(Utc::now, midnight);
    let since = match args.supplied_since {
        Some(date) => midnight(date),
        None => until
            .checked_sub_days(Days::new(args.days))
            .context("--days reaches too far back")?,
    };
    ensure!(since < until, "the time asked for is empty");
    Ok((since, until))
}

fn midnight(date: NaiveDate) -> DateTime<Utc> {
    date.and_time(chrono::NaiveTime::MIN).and_utc()
}

fn before_mistake(requests: Vec<TurnRequest>, pair: &Pair) -> Vec<TurnRequest> {
    let last = pair.mistake_request.unwrap_or(i64::MAX);
    requests
        .into_iter()
        .filter(|request| request.request_id <= last)
        .collect()
}

async fn replay(args: &Args, persist: PersistHandle) -> anyhow::Result<()> {
    let pairs: Vec<Pair> = data::read_pairs(&args.pairs)?
        .into_iter()
        .filter(|pair| pair.confirmed.unwrap_or(args.unconfirmed))
        .collect();
    ensure!(
        !pairs.is_empty(),
        "no confirmed pair in {}; --unconfirmed replays the others",
        args.pairs.display()
    );
    let embedder = match args.words_only {
        true => None,
        false => Some(data::embedder(&persist).await?),
    };
    let model = embedder.as_ref().map(EmbeddingService::model_name);
    let covering: Vec<i64> = pairs.iter().map(|pair| pair.lesson).collect();
    let lessons = data::lessons(&persist, &covering, model.as_deref().unwrap_or_default()).await?;
    let ids: Vec<i64> = pairs.iter().map(|pair| pair.turn).collect();
    let by_id = data::turns(&persist, &ids).await?;
    let projects: HashSet<i64> = by_id.values().map(|turn| turn.project_id).collect();
    let projects: Vec<i64> = projects.into_iter().collect();
    let accepted =
        data::turns_between(&persist, window(args)?, Some((&projects, args.uncorrected))).await?;
    let all: Vec<i64> = ids
        .into_iter()
        .chain(accepted.iter().map(|t| t.id))
        .collect();
    let mut asked = data::requests(&persist, &all).await?;
    let covered = pairs
        .iter()
        .filter_map(|pair| {
            let turn = by_id.get(&pair.turn)?.clone();
            let requests = asked.get(&pair.turn).cloned().unwrap_or_default();
            Some((turn, before_mistake(requests, pair), Some(pair.lesson)))
        })
        .collect();
    let plain = accepted
        .into_iter()
        .map(|turn| {
            let requests = asked.remove(&turn.id).unwrap_or_default();
            (turn, requests, None)
        })
        .collect();
    let replay = Arc::new(Replay {
        persist,
        embedder,
        lessons,
    });
    let covered = replayed(&replay, covered).await?;
    let plain = replayed(&replay, plain).await?;
    print_pairs(&pairs, &covered);
    print_table(args, &covered, &plain);
    Ok(())
}

fn print_pairs(pairs: &[Pair], covered: &[Seen]) {
    let confirmed = pairs.iter().filter(|p| p.confirmed == Some(true)).count();
    let marked = pairs.iter().filter(|p| p.mistake_request.is_some()).count();
    let empty = covered.iter().filter(|seen| seen.requests == 0).count();
    println!(
        "{} pairs, {confirmed} confirmed by a person; {marked} name the request that made the mistake.",
        pairs.len()
    );
    println!(
        "{} of their turns were found, {empty} of them with no stored request body left to replay.",
        covered.len()
    );
}

fn print_table(args: &Args, covered: &[Seen], plain: &[Seen]) {
    let replayed = covered.iter().filter(|seen| seen.requests > 0).count();
    let steps: usize = plain.iter().map(|seen| seen.tool_steps).sum();
    println!(
        "{} accepted turns with {steps} tool steps stand for the requests with nothing to cover.\n",
        plain.len()
    );
    println!(
        "| Query | Scored by | Lesson first | In the top three | A lesson passes with nothing to cover |"
    );
    println!("|---|---|---|---|---|");
    for (scoring, by) in SCORINGS.iter().enumerate() {
        if args.words_only && scoring == 0 {
            continue;
        }
        for (query, name) in QUERIES.iter().enumerate() {
            let at = (query, scoring);
            let ranks: Vec<usize> = covered
                .iter()
                .filter_map(|seen| seen.ranks.get(&at).copied())
                .collect();
            let first = ranks.iter().filter(|rank| **rank == 0).count();
            let passed: usize = plain.iter().filter_map(|seen| seen.passed.get(&at)).sum();
            println!(
                "| {name} | {by} | {first} of {replayed} | {} of {replayed} | {passed} of {steps} ({:.1}%) |",
                ranks.len(),
                share(passed, steps)
            );
        }
    }
}

fn share(part: usize, whole: usize) -> f64 {
    if whole == 0 {
        return 0.0;
    }
    100.0 * part as f64 / whole as f64
}
