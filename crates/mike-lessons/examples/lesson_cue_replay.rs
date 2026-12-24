use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, ensure};
use chrono::{DateTime, Days, NaiveDate, Utc};
use clap::Parser;
use futures::stream::{self, StreamExt as _, TryStreamExt as _};
use mike_lessons::analysis::embeddings::EmbeddingService;
use mike_lessons::store::persistence::PersistHandle;

use data::{Lesson, Pair, Turn, TurnRequest};
use matcher::{QUERIES, Replay, Seen};

#[path = "lesson_cue_replay/covered.rs"]
mod covered;
#[path = "lesson_cue_replay/data.rs"]
mod data;
#[path = "lesson_cue_replay/matcher.rs"]
mod matcher;
#[path = "lesson_cue_replay/steps.rs"]
mod steps;

const DATABASE_URL: &str = "LESSON_CUE_DATABASE_URL";
const TURNS_AT_ONCE: usize = 4;
const BEFORE_THE_MISTAKE: &str =
    "Turns whose pair names the mistake: requests up to the one whose answer made it.";
const WHOLE_TURN: &str = "Turns whose pair does not name the mistake: the whole turn, mistake and \
all. This favours the queries that read the agent's steps, so it does not decide between them.";
const SCORINGS: [&str; 2] = ["cosine and words", "words"];

#[derive(Parser)]
struct Args {
    #[arg(long)]
    pairs: PathBuf,
    #[arg(long)]
    unconfirmed: bool,
    #[arg(long)]
    candidates: bool,
    #[arg(long, requires = "candidates")]
    show: bool,
    #[arg(long)]
    steps: Option<i64>,
    #[arg(long)]
    supplied_since: Option<NaiveDate>,
    #[arg(long)]
    until: Option<NaiveDate>,
    #[arg(long, default_value_t = 30)]
    days: u64,
    #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(i64).range(0..))]
    uncorrected: i64,
    #[arg(long)]
    words_only: bool,
    #[arg(long)]
    allow_remote: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let url = std::env::var(DATABASE_URL).with_context(|| {
        format!("{DATABASE_URL} is not set; scripts/lesson-cue-replay/run sets it")
    })?;
    let persist = PersistHandle::connect_read_only(&url).await?;
    if args.candidates {
        let checked = data::read_pairs(&args.pairs)?;
        return covered::print_candidates(&persist, window(&args)?, &checked, args.show).await;
    }
    if let Some(turn) = args.steps {
        return print_steps(persist, turn).await;
    }
    if args.supplied_since.is_some() {
        let checked = data::read_pairs(&args.pairs)?;
        return covered::print_supplied(&persist, window(&args)?, &checked).await;
    }
    replay(&args, persist).await
}

struct Work {
    turn: Turn,
    requests: Vec<TurnRequest>,
    pair: Option<Pair>,
}

impl Work {
    async fn replayed(self, replay: Arc<Replay>) -> anyhow::Result<Seen> {
        let covering = self.pair.as_ref().map(|pair| pair.lesson);
        let mistake = self.pair.and_then(|pair| pair.mistake);
        let seen = replay.turn(&self.turn, &self.requests, covering).await?;
        Ok(Seen {
            mistake_named: mistake.is_some(),
            ..seen
        })
    }
}

async fn replayed(replay: &Arc<Replay>, work: Vec<Work>) -> anyhow::Result<Vec<Seen>> {
    stream::iter(work)
        .map(|work| tokio::spawn(work.replayed(Arc::clone(replay))))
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
    let last = pair.last_request().unwrap_or(i64::MAX);
    requests
        .into_iter()
        .filter(|request| request.request_id <= last)
        .collect()
}

fn pairs_to_replay(args: &Args) -> anyhow::Result<Vec<Pair>> {
    let pairs: Vec<Pair> = data::read_pairs(&args.pairs)?
        .into_iter()
        .filter(|pair| pair.confirmed.unwrap_or(args.unconfirmed))
        .collect();
    ensure!(
        !pairs.is_empty(),
        "no confirmed pair in {}; --unconfirmed replays the others",
        args.pairs.display()
    );
    Ok(pairs)
}

fn work_of(
    pair: Pair,
    turns: &HashMap<i64, Turn>,
    lessons: &[Lesson],
    asked: &HashMap<i64, Vec<TurnRequest>>,
) -> anyhow::Result<Work> {
    let turn = turns.get(&pair.turn).context("no such turn")?.clone();
    let lesson = lessons
        .iter()
        .find(|lesson| lesson.injectable.id == pair.lesson)
        .context("no such lesson, or it is one of an agent's own")?;
    ensure!(
        lesson.for_the_operator(),
        "the lesson is for a stage role, and the replay asks as the operator's session"
    );
    let requests = asked.get(&pair.turn).cloned().unwrap_or_default();
    if let Some(mistake) = pair.last_request() {
        ensure!(
            requests
                .iter()
                .any(|r| r.in_turn && r.request_id == mistake),
            "request {mistake} is not one of the turn's main requests"
        );
    }
    Ok(Work {
        turn,
        requests: before_mistake(requests, &pair),
        pair: Some(pair),
    })
}

async fn replay(args: &Args, persist: PersistHandle) -> anyhow::Result<()> {
    let pairs = pairs_to_replay(args)?;
    let embedder = match args.words_only {
        true => None,
        false => Some(data::embedder(&persist, args.allow_remote).await?),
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
    let mut covered = Vec::new();
    for pair in pairs {
        let named = format!("turn {}, lesson {}", pair.turn, pair.lesson);
        match work_of(pair, &by_id, &lessons, &asked) {
            Ok(work) => covered.push(work),
            Err(reason) => eprintln!("left out: {named}: {reason}"),
        }
    }
    ensure!(!covered.is_empty(), "no pair is left to replay");
    let plain = accepted
        .into_iter()
        .map(|turn| {
            let requests = asked.remove(&turn.id).unwrap_or_default();
            Work {
                turn,
                requests,
                pair: None,
            }
        })
        .collect();
    let limit = data::lessons_at_once(&persist).await?;
    let replay = Arc::new(Replay {
        persist,
        embedder,
        limit,
        lessons,
    });
    let covered = replayed(&replay, covered).await?;
    let plain: Vec<Seen> = replayed(&replay, plain)
        .await?
        .into_iter()
        .filter(|seen| seen.requests > 0)
        .collect();
    print_pairs(&covered);
    let (named, unnamed): (Vec<Seen>, Vec<Seen>) =
        covered.into_iter().partition(|seen| seen.mistake_named);
    for (title, turns) in [(BEFORE_THE_MISTAKE, named), (WHOLE_TURN, unnamed)] {
        if !turns.is_empty() {
            println!("\n{title}\n");
            print_table(args, &turns, &plain);
        }
    }
    Ok(())
}

async fn print_steps(persist: PersistHandle, id: i64) -> anyhow::Result<()> {
    let turns = data::turns(&persist, &[id]).await?;
    ensure!(turns.contains_key(&id), "no such turn");
    let mut asked = data::requests(&persist, &[id]).await?;
    let requests = asked.remove(&id).unwrap_or_default();
    for (request, calls) in matcher::calls_made(&persist, &requests).await? {
        let calls = match calls.is_empty() {
            true => "no tool call".to_owned(),
            false => calls.join("\n  "),
        };
        eprintln!("request {request} was answered with:\n  {calls}");
    }
    Ok(())
}

fn print_pairs(covered: &[Seen]) {
    let marked = covered.iter().filter(|seen| seen.mistake_named).count();
    let empty = covered.iter().filter(|seen| seen.requests == 0).count();
    println!(
        "{} pairs replayed; {marked} name the request that made the mistake, {empty} have no stored \
request body left.",
        covered.len()
    );
}

fn print_table(args: &Args, covered: &[Seen], plain: &[Seen]) {
    let replayed = covered.iter().filter(|seen| seen.requests > 0).count();
    let steps: usize = plain.iter().map(|seen| seen.tool_steps).sum();
    println!(
        "{} accepted turns with {steps} tool steps stand for the requests with nothing to cover. Mike gives a \
lesson once a turn, so Given and the last column leave out the ones given on an earlier request. The \
ranks are among all lessons.\n",
        plain.len()
    );
    println!(
        "| Query | Scored by | Lesson first | In the top three | Given | A lesson passes with nothing to cover |"
    );
    println!("|---|---|---|---|---|---|");
    for (scoring, by) in SCORINGS.iter().enumerate() {
        if args.words_only && scoring == 0 {
            continue;
        }
        for (query, (name, _)) in QUERIES.iter().enumerate() {
            let at = (query, scoring);
            let ranks: Vec<usize> = covered
                .iter()
                .filter_map(|seen| seen.ranks.get(&at).copied())
                .collect();
            let within = |top: usize| ranks.iter().filter(|rank| **rank < top).count();
            let passed: usize = plain.iter().filter_map(|seen| seen.passed.get(&at)).sum();
            println!(
                "| {name} | {by} | {} of {replayed} | {} of {replayed} | {} of {replayed} | {passed} of {steps} ({:.1}%) |",
                within(1),
                within(3),
                covered
                    .iter()
                    .filter(|seen| seen.given.contains(&at))
                    .count(),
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
