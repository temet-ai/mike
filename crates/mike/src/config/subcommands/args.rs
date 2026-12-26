use std::path::PathBuf;

use chrono::{DateTime, Utc};

use clap::Args;
use clap::builder::PossibleValuesParser;

#[derive(Debug, Clone, Args)]
pub struct PrintConfigArgs {
    #[arg(long, conflicts_with = "paths")]
    pub shell: bool,
    #[arg(
        long,
        help = "Print resolved installation paths as JSON without contacting services"
    )]
    pub paths: bool,
    #[arg(
        long,
        help = "Name or uuid of the machine whose settings in force to list (default: this machine)"
    )]
    pub machine: Option<String>,
}

#[derive(Debug, Clone, Args)]
pub struct BackfillSessionPromptsArgs {
    #[arg(long, default_value_t = DEFAULT_MAX_BODY_BYTES)]
    pub max_body_bytes: i64,
}

pub(super) const DEFAULT_MAX_BODY_BYTES: i64 = 5_000_000;

#[derive(Debug, Clone, Args)]
pub struct BackfillToolDefinitionsArgs {
    #[arg(long, default_value_t = 1)]
    pub from: i64,
    #[arg(long)]
    pub to: Option<i64>,
    #[arg(long, default_value_t = DEFAULT_TOOL_BACKFILL_BATCH_SIZE)]
    pub batch_size: i64,
}

const DEFAULT_TOOL_BACKFILL_BATCH_SIZE: i64 = 500;

#[derive(Debug, Clone, Args)]
pub struct BackfillRequestEnvelopesArgs {
    #[arg(long, default_value_t = 1)]
    pub from: i64,
    #[arg(long)]
    pub to: Option<i64>,
    #[arg(long, default_value_t = DEFAULT_ENVELOPE_BACKFILL_BATCH_SIZE)]
    pub batch_size: i64,
}

const DEFAULT_ENVELOPE_BACKFILL_BATCH_SIZE: i64 = 100;

#[derive(Debug, Clone, Args)]
pub struct BackfillRequestSystemPromptsArgs {
    #[arg(long, default_value_t = DEFAULT_SYSTEM_PROMPT_BACKFILL_BATCH_SIZE)]
    pub batch_size: i64,
}

pub(super) const DEFAULT_SYSTEM_PROMPT_BACKFILL_BATCH_SIZE: i64 = 500;

#[derive(Debug, Clone, Args)]
pub struct CompactRequestBodiesArgs {
    #[arg(long, default_value_t = DEFAULT_COMPACTION_MIN_IDLE_DAYS)]
    pub min_idle_days: i32,
    #[arg(long, default_value_t = DEFAULT_COMPACTION_BATCH_SIZE)]
    pub batch_size: i64,
    /// First request id to consider; with --to, runners on disjoint ranges can run side by side.
    #[arg(long, default_value_t = 0)]
    pub from: i64,
    /// Last request id to consider (inclusive).
    #[arg(long, default_value_t = i64::MAX)]
    pub to: i64,
    #[arg(long, conflicts_with = "execute")]
    pub dry_run: bool,
    #[arg(long)]
    pub execute: bool,
}

const DEFAULT_COMPACTION_MIN_IDLE_DAYS: i32 = 14;

const DEFAULT_COMPACTION_BATCH_SIZE: i64 = 50;

#[derive(Debug, Clone, Args)]
pub struct BackfillSentContentArgs {
    #[arg(long, default_value_t = 1)]
    pub from: i64,
    #[arg(long)]
    pub to: Option<i64>,
    #[arg(long, default_value_t = DEFAULT_SENT_CONTENT_BATCH_SIZE)]
    pub batch_size: i64,
    #[arg(long, conflicts_with = "execute")]
    pub dry_run: bool,
    #[arg(long)]
    pub execute: bool,
}

const DEFAULT_SENT_CONTENT_BATCH_SIZE: i64 = 50;

#[derive(Debug, Clone, Args)]
pub struct RepairSessionPromptsArgs {
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Args)]
pub struct RestampSidecarOriginsArgs {
    #[arg(long, default_value_t = DEFAULT_SYSTEM_PROMPT_BACKFILL_BATCH_SIZE)]
    pub batch_size: i64,
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Args)]
pub struct RepairRepeatedMessagesArgs {
    #[arg(long)]
    pub execute: bool,
    #[arg(long, default_value_t = 2000)]
    pub batch_size: usize,
    #[arg(long, default_value_t = usize::MAX)]
    pub max_batches: usize,
    #[arg(long, default_value_t = 60)]
    pub idle_minutes: i32,
}

#[derive(Debug, Clone, Args)]
pub struct SweepOrphanedMessagesArgs {
    #[arg(long)]
    pub execute: bool,
    #[arg(long, default_value_t = 2000)]
    pub batch_size: i64,
}

#[derive(Debug, Clone, Args)]
pub struct BackfillLessonInjectionsArgs {
    #[arg(long)]
    pub dry_run: bool,
    #[arg(long, default_value_t = 1)]
    pub from: i64,
    #[arg(long)]
    pub to: Option<i64>,
}

#[derive(Debug, Clone, Args)]
pub struct ReclaimSpaceArgs {
    #[arg(long)]
    pub table: String,
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Args)]
pub struct DetectLessonRelationsArgs {
    #[arg(long)]
    pub dry_run: bool,
    #[arg(long)]
    pub project: Option<String>,
}

pub(super) const DEFAULT_DOSSIER_BACKFILL_FROM: &str = "2026-07-27T00:00:00Z";

#[derive(Debug, Clone, Args)]
pub struct DossierBackfillArgs {
    #[arg(long, default_value = DEFAULT_DOSSIER_BACKFILL_FROM)]
    pub from: String,
    #[arg(long)]
    pub until: Option<String>,
    #[arg(long, value_parser = ["classify", "ledger", "facts", "entries", "steering-facts", "all"], default_value = "all")]
    pub stage: String,
    #[arg(long, default_value_t = 50)]
    pub batch_sessions: i64,
    #[arg(long)]
    pub execute: bool,
}

pub(super) const PARITY_SOURCES: [&str; 2] = ["j2-text", "stored"];
pub(super) const PARITY_AS_OF: [&str; 2] = ["cutoff", "close"];

fn parse_timestamp(text: &str) -> Result<DateTime<Utc>, String> {
    DateTime::parse_from_rfc3339(text)
        .map(|parsed| parsed.with_timezone(&Utc))
        .map_err(|error| format!("not an RFC 3339 timestamp: {text} ({error})"))
}

#[derive(Debug, Clone, Args)]
pub struct DossierParityArgs {
    #[arg(long, required_unless_present = "dispositions")]
    pub against: Option<PathBuf>,
    #[arg(long, value_parser = parse_timestamp, default_value = "2026-07-27T00:00:00Z")]
    pub from: DateTime<Utc>,
    #[arg(long, value_parser = parse_timestamp, default_value = "2026-09-23T17:22:00Z")]
    pub cutoff: DateTime<Utc>,
    #[arg(long, value_parser = parse_timestamp)]
    pub horizon: Option<DateTime<Utc>>,
    #[arg(long, value_parser = PARITY_SOURCES, default_value = "j2-text")]
    pub source: String,
    #[arg(long, value_parser = PARITY_AS_OF, default_value = "cutoff")]
    pub as_of: String,
    #[arg(long, default_value = "jc01-parity")]
    pub out: PathBuf,
    #[arg(long)]
    pub max_diff: Option<usize>,
    #[arg(long, conflicts_with = "dispositions")]
    pub compare_as_of: bool,
    #[arg(long)]
    pub dispositions: bool,
}

#[derive(Debug, Clone, Args)]
pub struct OriginBackfillArgs {
    #[arg(long, value_parser = parse_timestamp, default_value = "2026-09-17T00:00:00Z")]
    pub since: DateTime<Utc>,
    #[arg(long, value_parser = parse_timestamp)]
    pub until: Option<DateTime<Utc>>,
    #[arg(long, default_value_t = 500)]
    pub batch: i64,
    #[arg(long, default_value = "jc01-origin-backfill")]
    pub out: PathBuf,
    #[arg(
        long,
        value_delimiter = ',',
        help = "Also file these turns as a program's, for prompts that a program typed and that nothing stored shows"
    )]
    pub program_turns: Vec<i64>,
    #[arg(
        long,
        value_delimiter = ',',
        help = "File these turns as the operator's again, for prompts a person typed that were taken for a program's"
    )]
    pub person_turns: Vec<i64>,
    #[arg(
        long,
        help = "Only file prompts by who typed them, and leave the other repairs of this command out"
    )]
    pub prompts_only: bool,
    #[arg(long)]
    pub execute: bool,
}

#[derive(Debug, Clone, Args)]
pub struct InterjectionsBackfillArgs {
    #[arg(
        long,
        value_parser = parse_timestamp,
        help = "Record what the operator typed into program-started sessions from this RFC 3339 time on"
    )]
    pub from: DateTime<Utc>,
    #[arg(
        long,
        help = "Write the rows and classify each with one model call; without it, only count them"
    )]
    pub execute: bool,
}

#[derive(Debug, Clone, Args)]
#[command(
    about = "Have the Claude judge answer a number of stored decision questions again, as labels to score the decision model on",
    long_about = "Have the Claude judge answer a number of stored decision questions again, as labels to score the decision model on.\n\nThe hourly worker asks about one call an hour at each decision point. This command asks about as many as you name, drawn at random by the worker's own rule, with the model of the setting judge_lessons.model. A call that already has a second answer is not asked about again. The labels count like the worker's, and do not use up its daily limit (decision_labels.second_judge_per_day). Without --execute it only prints how many calls it would ask about."
)]
pub struct SecondAnswersArgs {
    #[arg(
        long,
        value_name = "POINT",
        value_parser = PossibleValuesParser::new(crate::decision_labels::second_judge::points()),
        help = "Ask at this decision point only; without it, at every point the hourly worker asks at"
    )]
    pub point: Option<String>,
    #[arg(
        long,
        value_name = "N",
        value_parser = clap::value_parser!(u16).range(1..=1000),
        help = "How many second answers to store at each point. A call that was left undecided, or whose answer failed, is replaced by another"
    )]
    pub count: u16,
    #[arg(
        long,
        value_name = "TIME",
        value_parser = parse_timestamp,
        help = "Draw from the calls since this RFC 3339 time; without it, from the last 24 hours, as the worker does"
    )]
    pub from: Option<DateTime<Utc>>,
    #[arg(
        long,
        help = "Ask and store, with one Claude call for each answer, three at a time. It stops at the first refusal, such as a usage limit, and keeps what it stored"
    )]
    pub execute: bool,
}

#[derive(Debug, Clone, Args)]
pub struct FinishCheckLessonsArgs {
    #[arg(
        long,
        default_value_t = 200,
        help = "Read at most this many finds, oldest first, from the last 30 days. Each takes up to two paid model calls, which the hourly call limit in Settings does not hold back"
    )]
    pub limit: i64,
    #[arg(
        long,
        help = "Print the whole text of what each session found missing under its rule"
    )]
    pub texts: bool,
    #[arg(long, help = "Print JSON, always with the whole texts")]
    pub json: bool,
    #[arg(
        long,
        value_name = "FILE",
        help = "Write which turn and session each numbered find is from to this new file. They are never printed"
    )]
    pub sessions: Option<std::path::PathBuf>,
}

#[derive(Debug, Clone, Args)]
pub struct DossierRenderArgs {
    #[arg(long, required_unless_present = "e_parity")]
    pub session: Option<String>,
    #[arg(long)]
    pub as_of: Option<String>,
    #[arg(long, default_value = "knowledge")]
    pub mode: String,
    #[arg(long, default_value = "none")]
    pub audience: String,
    #[arg(long)]
    pub turn: Option<i64>,
    #[arg(long)]
    pub sections: Option<String>,
    #[arg(long)]
    pub budget_chars: Option<usize>,
    #[arg(long)]
    pub full_view: bool,
    #[arg(long, conflicts_with = "session")]
    pub e_parity: Option<PathBuf>,
    #[arg(long)]
    pub out: Option<PathBuf>,
}
