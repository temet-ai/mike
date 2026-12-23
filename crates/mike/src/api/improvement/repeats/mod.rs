mod choose;
mod group;
mod judge;
#[cfg(test)]
mod other_words_db_tests;
#[cfg(test)]
mod page_db_tests;
mod pairs;
mod part;
mod renew;

use std::collections::HashSet;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::state::AppState;
use crate::store::persistence::PersistError;
use crate::store::persistence::improvement::repeats::{AskKind, PushbackPrompt};

pub(crate) use part::part;

const DEFAULT_WEEKS: i64 = 12;
const DEFAULT_MIN_COUNT: usize = 3;
const DEFAULT_THRESHOLD: f32 = 0.84;
const MIN_SPAN_DAYS: i64 = 7;
const LIVE_DAYS: i64 = 14;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct RepeatsQuery {
    pub weeks: Option<i64>,
    pub min: Option<usize>,
    pub threshold: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct RepeatItem {
    pub turn_id: i64,
    pub session_id: Uuid,
    pub at: DateTime<Utc>,
    pub project_path: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said_before: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct RepeatGroup {
    pub id: i64,
    pub n: usize,
    pub first_at: DateTime<Utc>,
    pub last_at: DateTime<Utc>,
    pub projects: Vec<String>,
    pub weekly: Vec<u32>,
    pub live: bool,
    pub items: Vec<RepeatItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct RepeatsResponse {
    pub weeks: i64,
    pub threshold: f32,
    pub min_count: usize,
    pub turns: usize,
    pub duplicates: usize,
    pub computed_at: DateTime<Utc>,
    pub week_starts: Vec<NaiveDate>,
    pub groups: Vec<RepeatGroup>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Shape {
    weeks: i64,
    min_count: usize,
    threshold: f32,
}

impl Shape {
    fn asked_for(q: &RepeatsQuery) -> Self {
        Self {
            weeks: q.weeks.unwrap_or(DEFAULT_WEEKS).clamp(1, 52),
            min_count: q.min.unwrap_or(DEFAULT_MIN_COUNT).clamp(2, 50),
            threshold: q.threshold.unwrap_or(DEFAULT_THRESHOLD).clamp(0.5, 0.99),
        }
    }

    fn is_kept(self) -> bool {
        self == Self::asked_for(&RepeatsQuery::default())
    }

    fn made(self, response: &RepeatsResponse) -> bool {
        self == Self {
            weeks: response.weeks,
            min_count: response.min_count,
            threshold: response.threshold,
        }
    }
}

fn since(now: DateTime<Utc>, weeks: i64) -> DateTime<Utc> {
    now - Duration::weeks(weeks)
}

fn error(status: StatusCode, message: String) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn item(p: &PushbackPrompt) -> RepeatItem {
    RepeatItem {
        turn_id: p.turn_id,
        session_id: p.session_id,
        at: p.at,
        project_path: p.project_path.clone(),
        text: p.text.clone(),
        said_before: p.said_before.clone(),
    }
}

const MACHINE_OPENERS: [&str; 8] = [
    "Coordinator wake",
    "coordinator wake",
    "Acceptance seat",
    "acceptance pass:",
    "observer deep cycle",
    "Stop hook feedback:",
    "A session-scoped Stop hook",
    "Output token limit hit",
];

fn is_machine_written(text: &str) -> bool {
    let t = text.trim_start();
    MACHINE_OPENERS.iter().any(|opener| t.starts_with(opener))
}

fn first_of_each_text_per_session(prompts: Vec<PushbackPrompt>) -> Vec<PushbackPrompt> {
    let mut seen = HashSet::new();
    let is_first: Vec<bool> = prompts
        .iter()
        .map(|p| !is_machine_written(&p.text) && seen.insert((p.session_id, p.asked.trim())))
        .collect();
    prompts
        .into_iter()
        .zip(is_first)
        .filter_map(|(prompt, is_first)| is_first.then_some(prompt))
        .collect()
}

struct Compared {
    said: usize,
    kept: Vec<PushbackPrompt>,
    sim: Vec<Vec<f32>>,
}

impl Compared {
    fn of(prompts: Vec<PushbackPrompt>) -> Self {
        let said = prompts.len();
        let kept = first_of_each_text_per_session(prompts);
        let vectors: Vec<&[f32]> = kept.iter().map(|p| p.embedding.as_slice()).collect();
        let mut sim = group::cosine_matrix(&vectors);
        forget_likeness_of_goes(&kept, &mut sim);
        Self { said, kept, sim }
    }
}

fn forget_likeness_of_goes(kept: &[PushbackPrompt], sim: &mut [Vec<f32>]) {
    let goes = (0..kept.len()).filter(|&i| kept[i].kind == Some(AskKind::Go));
    for i in goes {
        for j in (0..kept.len()).filter(|&j| j != i) {
            sim[i][j] = 0.0;
            sim[j][i] = 0.0;
        }
    }
}

async fn beside_the_requests<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, PersistError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| PersistError::DataInvariant(format!("comparing the messages stopped: {e}")))
}

fn build_group(
    prompts: &[PushbackPrompt],
    members: &[usize],
    starts: &[DateTime<Utc>],
    now: DateTime<Utc>,
) -> RepeatGroup {
    let mut ordered: Vec<&PushbackPrompt> = members.iter().map(|&i| &prompts[i]).collect();
    ordered.sort_by_key(|p| (p.at, p.turn_id));
    let ats: Vec<DateTime<Utc>> = ordered.iter().map(|p| p.at).collect();
    let mut projects: Vec<String> = ordered.iter().map(|p| p.project_path.clone()).collect();
    projects.sort();
    projects.dedup();
    let first_at = ats[0];
    let last_at = ats[ats.len() - 1];
    RepeatGroup {
        id: ordered.iter().map(|p| p.turn_id).min().unwrap_or(0),
        n: ordered.len(),
        first_at,
        last_at,
        projects,
        weekly: group::weekly_counts(&ats, starts),
        live: now - last_at <= Duration::days(LIVE_DAYS),
        items: ordered.iter().map(|p| item(p)).collect(),
    }
}

fn keeps(group: &RepeatGroup, min_count: usize) -> bool {
    let span = (group.last_at - group.first_at).num_days();
    let said: Vec<_> = group.items.iter().map(|i| (i.session_id, i.at)).collect();
    group::occasions(&said) >= min_count && (span >= MIN_SPAN_DAYS || group.projects.len() >= 2)
}

#[cfg(test)]
pub(crate) fn compute(
    prompts: &[PushbackPrompt],
    now: DateTime<Utc>,
    weeks: i64,
    min_count: usize,
    threshold: f32,
) -> RepeatsResponse {
    let shape = Shape {
        weeks,
        min_count,
        threshold,
    };
    assemble(&Compared::of(prompts.to_vec()), now, shape)
}

async fn compute_judged(
    judge: Option<&judge::Judge>,
    prompts: Vec<PushbackPrompt>,
    now: DateTime<Utc>,
    shape: Shape,
) -> Result<RepeatsResponse, PersistError> {
    let mut compared = compare(prompts).await?;
    if let Some(judge) = judge {
        compared = judge.refine(compared, shape.threshold).await?;
    }
    into_groups(compared, now, shape).await
}

async fn compare(prompts: Vec<PushbackPrompt>) -> Result<Compared, PersistError> {
    beside_the_requests(move || Compared::of(prompts)).await
}

async fn into_groups(
    compared: Compared,
    now: DateTime<Utc>,
    shape: Shape,
) -> Result<RepeatsResponse, PersistError> {
    beside_the_requests(move || assemble(&compared, now, shape)).await
}

fn assemble(compared: &Compared, now: DateTime<Utc>, shape: Shape) -> RepeatsResponse {
    let kept = &compared.kept;
    let starts = group::week_starts(now, shape.weeks);
    let mut groups: Vec<RepeatGroup> = group::star_groups(&compared.sim, shape.threshold)
        .iter()
        .map(|members| build_group(kept, members, &starts, now))
        .filter(|g| keeps(g, shape.min_count))
        .collect();
    groups.sort_by(|a, b| b.n.cmp(&a.n).then(a.id.cmp(&b.id)));
    RepeatsResponse {
        weeks: shape.weeks,
        threshold: shape.threshold,
        min_count: shape.min_count,
        turns: kept.len(),
        duplicates: compared.said - kept.len(),
        computed_at: now,
        week_starts: starts.iter().map(|s| s.date_naive()).collect(),
        groups,
    }
}

pub(crate) async fn get_repeats(
    State(state): State<AppState>,
    Query(q): Query<RepeatsQuery>,
) -> Response {
    let Some(persist) = state.persist() else {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "session persistence is disabled".to_owned(),
        );
    };
    let shape = Shape::asked_for(&q);
    let found = if shape.is_kept() {
        renew::last_result(&state, persist, shape).await
    } else {
        renew::without_asking(&state, persist, shape).await
    };
    match found {
        Ok(response) => Json(response).into_response(),
        Err(e) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("persistence error: {e}"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn prompt(turn_id: i64, day: u32, project: &str, text: &str, v: [f32; 2]) -> PushbackPrompt {
        let norm = (v[0] * v[0] + v[1] * v[1]).sqrt();
        PushbackPrompt {
            turn_id,
            session_id: Uuid::from_u128(turn_id.unsigned_abs().into()),
            at: Utc.with_ymd_and_hms(2026, 10, day, 9, 0, 0).unwrap(),
            project_path: format!("/mnt/data/projects/{project}"),
            text: text.to_owned(),
            embedding: vec![v[0] / norm, v[1] / norm],
            kind: None,
            said_before: None,
            asked: text.to_owned(),
        }
    }

    #[test]
    fn compute_groups_the_same_ask_across_a_week_and_drops_a_one_day_pair() {
        let now = Utc.with_ymd_and_hms(2026, 10, 16, 12, 0, 0).unwrap();
        let prompts = vec![
            prompt(1, 1, "gg", "commit and push", [1.0, 0.0]),
            prompt(2, 8, "gg", "commit and push everything", [1.0, 0.05]),
            prompt(3, 15, "mike", "push it", [1.0, 0.1]),
            prompt(4, 15, "mike", "fix the colours", [0.0, 1.0]),
            prompt(5, 15, "mike", "fix the colours now", [0.05, 1.0]),
            prompt(6, 15, "mike", "fix colours", [0.1, 1.0]),
        ];
        let out = compute(&prompts, now, 2, 3, 0.9);
        assert_eq!(out.turns, 6);
        assert_eq!(out.groups.len(), 1);
        let g = &out.groups[0];
        assert_eq!((g.id, g.n), (1, 3));
        assert_eq!(
            g.projects,
            vec!["/mnt/data/projects/gg", "/mnt/data/projects/mike"]
        );
        assert!(g.live);
        assert_eq!(g.weekly, vec![1, 1]);
        assert_eq!(g.items[0].project_path, "/mnt/data/projects/gg");
    }

    #[test]
    fn compute_keeps_a_same_day_group_when_it_spans_two_projects() {
        let now = Utc.with_ymd_and_hms(2026, 10, 16, 12, 0, 0).unwrap();
        let prompts = vec![
            prompt(1, 15, "gg", "where is the artifact", [1.0, 0.0]),
            prompt(
                2,
                15,
                "mike",
                "where is the artifact i asked for",
                [1.0, 0.02],
            ),
            prompt(3, 15, "mike", "artifact?", [1.0, 0.04]),
        ];
        let out = compute(&prompts, now, 4, 3, 0.9);
        assert_eq!(out.groups.len(), 1);
        assert_eq!(out.groups[0].projects.len(), 2);
    }

    #[test]
    fn compute_counts_the_same_text_once_per_session_and_again_in_another_session() {
        let now = Utc.with_ymd_and_hms(2026, 10, 16, 12, 0, 0).unwrap();
        let mut prompts = vec![
            prompt(1, 1, "gg", "create a mr", [1.0, 0.0]),
            prompt(2, 1, "gg", "create a mr", [1.0, 0.0]),
            prompt(3, 1, "gg", "create a mr ", [1.0, 0.0]),
            prompt(4, 9, "gg", "create a mr", [1.0, 0.0]),
            prompt(5, 15, "gg", "create the mr", [1.0, 0.02]),
        ];
        for at in [0, 1, 2, 4] {
            prompts[at].session_id = Uuid::nil();
        }
        let out = compute(&prompts, now, 3, 3, 0.9);
        assert_eq!((out.turns, out.duplicates), (3, 2));
        assert_eq!(out.groups.len(), 1);
        assert_eq!(out.groups[0].n, 3);
        assert_eq!(
            out.groups[0]
                .items
                .iter()
                .map(|i| i.turn_id)
                .collect::<Vec<_>>(),
            vec![1, 4, 5]
        );
    }

    #[test]
    fn compute_leaves_out_prompts_a_seat_or_hook_wrote() {
        let now = Utc.with_ymd_and_hms(2026, 10, 16, 12, 0, 0).unwrap();
        let prompts = vec![
            prompt(
                1,
                1,
                "gg",
                "Coordinator wake: fleet abc. Run the wake loop",
                [1.0, 0.0],
            ),
            prompt(
                2,
                8,
                "gg",
                "Coordinator wake for fleet def (0a1f434b): run the wake loop",
                [1.0, 0.0],
            ),
            prompt(3, 15, "mike", "  Stop hook feedback: not met", [1.0, 0.01]),
            prompt(
                4,
                15,
                "mike",
                "what is the status of the above?",
                [0.0, 1.0],
            ),
        ];
        let out = compute(&prompts, now, 3, 2, 0.9);
        assert_eq!((out.turns, out.duplicates), (1, 3));
        assert!(out.groups.is_empty());
    }

    #[test]
    fn compute_drops_a_group_said_twice_in_one_hour_of_a_session() {
        let now = Utc.with_ymd_and_hms(2026, 10, 16, 12, 0, 0).unwrap();
        let mut prompts = vec![
            prompt(1, 1, "gg", "put the map left", [1.0, 0.0]),
            prompt(2, 1, "gg", "the map goes left", [1.0, 0.02]),
            prompt(3, 15, "mike", "map to the left", [1.0, 0.04]),
        ];
        assert_eq!(compute(&prompts, now, 3, 3, 0.9).groups.len(), 1);

        prompts[1].session_id = prompts[0].session_id;

        assert!(compute(&prompts, now, 3, 3, 0.9).groups.is_empty());
    }

    fn six_hundred_messages() -> Vec<PushbackPrompt> {
        (0..600)
            .map(|n| prompt(n, 15, "ferry", &format!("message {n}"), [1.0, n as f32]))
            .collect()
    }

    #[tokio::test]
    async fn compare_leaves_its_thread_to_other_requests() -> anyhow::Result<()> {
        let other_request = tokio::spawn(async {});

        let compared = compare(six_hundred_messages()).await?;

        assert!(other_request.is_finished());
        assert_eq!(compared.sim.len(), 600);
        Ok(())
    }

    #[tokio::test]
    async fn into_groups_leaves_its_thread_to_other_requests() -> anyhow::Result<()> {
        let now = Utc.with_ymd_and_hms(2026, 10, 16, 12, 0, 0).unwrap();
        let compared = Compared::of(six_hundred_messages());
        let other_request = tokio::spawn(async {});

        let shape = Shape::asked_for(&RepeatsQuery::default());
        let out = into_groups(compared, now, shape).await?;

        assert!(other_request.is_finished());
        assert_eq!(out.turns, 600);
        Ok(())
    }

    #[test]
    fn compute_two_projects_in_folders_of_one_name_stay_two() {
        let now = Utc.with_ymd_and_hms(2026, 10, 16, 12, 0, 0).unwrap();
        let prompts = vec![
            prompt(1, 15, "harbour/docs", "write it plainly", [1.0, 0.0]),
            prompt(2, 15, "ferry/docs", "write this plainly", [1.0, 0.02]),
            prompt(3, 15, "ferry/docs", "plainly, please", [1.0, 0.04]),
        ];
        let out = compute(&prompts, now, 4, 3, 0.9);
        assert_eq!(out.groups.len(), 1);
        assert_eq!(out.groups[0].projects.len(), 2);
    }
}
