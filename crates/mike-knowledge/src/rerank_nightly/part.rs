use std::cmp::Ordering;
use std::time::Duration;

use super::first_ten::GRADING_PROMPT;
use super::records::seed_from_pass_trace;
use super::spawn_rerank_nightly;
use crate::api::project_knowledge::rerank_pass::rerank_pass;
use crate::parts::{FromRef, Job, Part, PartSettings, Route, SettingReader};
use crate::search_ranking::tuning;
use crate::semantic::KnowledgeState;
use crate::settings::SettingApplies;
use crate::web_base::route_manifest::{Coverage, route};
use crate::worker_roles::{Need, RoleSpec};
use crate::worker_state::{Cadence, WorkerSpec};

pub const TUNING_KEY: &str = "rerank.tuning.enabled";
pub const TICK_INTERVAL: Duration = Duration::from_secs(600);

pub static ROLE: RoleSpec = RoleSpec {
    name: "rerank_nightly",
    needs: Need::Reranker,
};

pub const WORKER: WorkerSpec = WorkerSpec::new(
    "rerank_nightly",
    Cadence::Window {
        tick: TICK_INTERVAL,
    },
)
.role(&ROLE)
.seed(seed_from_pass_trace);

pub const PAIRS: WorkerSpec = WorkerSpec::new(
    "rerank_nightly:pairs",
    Cadence::WindowOnce {
        tick: TICK_INTERVAL,
    },
);

pub fn part<S>() -> Part<S>
where
    S: Clone + Send + Sync + 'static,
    KnowledgeState: FromRef<S>,
{
    Part {
        settings: NightSettings::declared(),
        jobs: vec![Job::new(&[WORKER, PAIRS], spawn_rerank_nightly)],
        routes: vec![
            Route::new(
                route(
                    "POST",
                    "/api/knowledge/rerank-pass",
                    Coverage::Exempt {
                        reason: "operator runs the overnight rerank pass now",
                    },
                ),
                rerank_pass,
            )
            .waited(),
        ],
        ..Part::named("rerank_nightly")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NightSettings {
    pub tuning_enabled: bool,
    pub start_hour_utc: u32,
    pub end_hour_utc: u32,
    pub max_load_per_cpu: f64,
    pub lookback_days: i64,
    pub min_graded_searches: usize,
    pub min_gain: f64,
    pub lesson_pair_min_score: f64,
    pub related_per_thread: usize,
    pub grading_prompt: String,
}

impl PartSettings for NightSettings {
    const GROUP: &'static str = "Overnight reranking";
    const APPLIES: SettingApplies = SettingApplies::NextCycle;

    fn read(from: &mut SettingReader<'_>) -> Self {
        Self {
            tuning_enabled: from.bool(
                TUNING_KEY,
                false,
                "Overnight reranker tuning",
                "Let the overnight worker grade the day's searches with the reranker and adjust ranking settings when the graded results improve. Each change is recorded as a setting with the source rerank_tuner.",
            ),
            start_hour_utc: from.int(
                "rerank.nightly.start_hour_utc",
                22,
                0..=23,
                "Overnight window start (UTC hour)",
                "Hour of the day, in UTC, from which the overnight reranker pass may run.",
            ),
            end_hour_utc: from.int(
                "rerank.nightly.end_hour_utc",
                4,
                0..=23,
                "Overnight window end (UTC hour)",
                "Hour of the day, in UTC, at which the overnight pass stops starting. The same start and end hour means it never runs on its own.",
            ),
            max_load_per_cpu: from.float(
                "rerank.nightly.max_load_per_cpu",
                0.5,
                0.0..=4.0,
                "Load ceiling per CPU",
                "The pass starts, and keeps grading, only while the one-minute load average divided by the CPU count is at or under this.",
            ),
            lookback_days: from.int(
                "rerank.tuning.lookback_days",
                14,
                1..=90,
                "Tuning lookback (days)",
                "How many days of graded searches the tuner learns from.",
            ),
            min_graded_searches: from.int(
                "rerank.tuning.min_graded_searches",
                tuning::MIN_GRADED_SEARCHES,
                1..=10_000,
                "Graded searches before tuning",
                "The tuner changes nothing until at least this many graded searches are inside the lookback.",
            ),
            min_gain: from.float(
                "rerank.tuning.min_gain",
                tuning::MIN_GAIN,
                0.0..=1.0,
                "Smallest gain kept",
                "A ranking change is kept only when the share of used results in the top five rises by at least this much.",
            ),
            lesson_pair_min_score: from.float(
                "rerank.lesson_pairs.min_score",
                0.5,
                -10.0..=10.0,
                "Lesson pair score",
                "Two lessons go to the relation detector first when the reranker scores them at least this close.",
            ),
            related_per_thread: from.int(
                "rerank.related.per_thread",
                10,
                1..=50,
                "Related items kept per thread",
                "How many reranked related items the overnight pass keeps for each work thread's card.",
            ),
            grading_prompt: from.text(
                "rerank_nightly.grading_prompt",
                GRADING_PROMPT,
                16_384,
                "Search grading query",
                "The text the reranker scores each of a search's first ten results against when the overnight pass grades it. {query} becomes the search query and {turn} the operator prompt of the turn that searched. The reranker is a cross-encoder, not a chat model, so this is a query, not instructions. Read at the start of every grading pass, overnight, as a catch-up or from Run now. A blank text falls back to the built-in one.",
            ),
        }
    }
}

impl NightSettings {
    pub fn in_window(&self, hour: u32) -> bool {
        let (start, end) = (self.start_hour_utc, self.end_hour_utc);
        match start.cmp(&end) {
            Ordering::Less => hour >= start && hour < end,
            Ordering::Greater => hour >= start || hour < end,
            Ordering::Equal => false,
        }
    }
}
