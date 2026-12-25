use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context as _, bail};
use chrono::{DateTime, Utc};
use mike_lessons::analysis::embeddings::{ALLOW_REMOTE_SETTING, EmbeddingConfig, EmbeddingService};
use mike_lessons::features_settings::RemindersOverlay;
use mike_lessons::features_settings::overlay::apply_overlay;
use mike_lessons::lesson_cache::{InjectableLesson, LessonAudience, LessonRoute};
use mike_lessons::settings::FeatureOverlays;
use mike_lessons::store::persistence::PersistHandle;
use serde::{Deserialize, Serialize};

const INJECTION: &str = "injection";
const STANDING: &str = "standing";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pair {
    pub turn: i64,
    pub lesson: i64,
    pub confirmed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mistake: Option<Mistake>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mistake {
    LastRequest,
    Request(i64),
}

impl Pair {
    pub fn last_request(&self) -> Option<i64> {
        match self.mistake? {
            Mistake::LastRequest => None,
            Mistake::Request(id) => Some(id),
        }
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Turn {
    pub id: i64,
    pub session: String,
    pub project_id: i64,
    pub machine: Option<String>,
    pub created_at: DateTime<Utc>,
    pub correction: Option<String>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct TurnRequest {
    pub turn_id: i64,
    pub request_id: i64,
    pub in_turn: bool,
    pub is_tool_loop: bool,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Supply {
    pub turn_id: i64,
    pub lesson_id: i64,
    pub route: String,
    pub with_prompt: bool,
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct LessonRow {
    pub id: i64,
    pub project_id: i64,
    pub kind: String,
    pub text: String,
    pub topic: Option<String>,
    pub revision: i32,
    pub source_session: Option<String>,
    pub audience: Option<String>,
    pub audience_role: Option<String>,
    pub machine: Option<String>,
    pub created_at: DateTime<Utc>,
    pub gone_at: Option<DateTime<Utc>>,
    pub route: String,
    pub offered: bool,
    pub vector: Option<Vec<f32>>,
}

pub struct Lesson {
    project_id: i64,
    machine: Option<String>,
    created_at: DateTime<Utc>,
    gone_at: Option<DateTime<Utc>>,
    route: String,
    offered: bool,
    pub vector: Option<Vec<f32>>,
    pub injectable: InjectableLesson,
}

impl Lesson {
    fn from_row(row: LessonRow) -> Self {
        Self {
            project_id: row.project_id,
            machine: row.machine,
            created_at: row.created_at,
            gone_at: row.gone_at,
            route: row.route,
            offered: row.offered,
            vector: row.vector,
            injectable: InjectableLesson {
                id: row.id,
                kind: row.kind,
                text: row.text,
                topic: row.topic,
                agent_id: None,
                revision: row.revision,
                route: LessonRoute::Injection,
                source_session: row.source_session,
                audience: LessonAudience::of_stored(row.audience.as_deref(), row.audience_role),
                situational: false,
            },
        }
    }

    pub fn for_the_operator(&self) -> bool {
        !matches!(self.injectable.audience, Some(LessonAudience::StageRole(_)))
    }

    pub fn offered_to(&self, turn: &Turn) -> bool {
        self.route == INJECTION && self.in_force_for(turn)
    }

    pub fn could_cover(&self, turn: &Turn) -> bool {
        (self.route == INJECTION || self.route == STANDING) && self.in_force_for(turn)
    }

    fn in_force_for(&self, turn: &Turn) -> bool {
        let shared = self
            .injectable
            .topic
            .as_deref()
            .is_some_and(|topic| topic.starts_with("shared:"));
        self.offered
            && (shared || self.project_id == turn.project_id)
            && (self.machine.is_none() || self.machine == turn.machine)
            && self.created_at < turn.created_at
            && self.gone_at.is_none_or(|gone| gone > turn.created_at)
            && !self.injectable.recorded_by(&turn.session)
    }
}

pub async fn embedder(
    persist: &PersistHandle,
    allow_remote: bool,
) -> anyhow::Result<EmbeddingService> {
    let service = EmbeddingService::new(&EmbeddingConfig::default());
    for (key, value) in &persist.fetch_settings().await? {
        if key.starts_with("embedding.") || (allow_remote && key == ALLOW_REMOTE_SETTING) {
            service.apply_setting(key, value);
        }
    }
    if let Some(reason) = service.unavailable_reason() {
        bail!("{reason}; --words-only leaves the embedding service out");
    }
    Ok(service)
}

pub async fn lessons_at_once(persist: &PersistHandle) -> anyhow::Result<usize> {
    let mut overlays = FeatureOverlays::default();
    for (key, value) in &persist.fetch_settings().await? {
        apply_overlay(&mut overlays, key, value);
    }
    Ok(overlays.get::<RemindersOverlay>().max_lessons_to_inject)
}

pub async fn lessons(
    persist: &PersistHandle,
    covering: &[i64],
    model: &str,
) -> anyhow::Result<Vec<Lesson>> {
    let rows: Vec<LessonRow> = sqlx::query_as(include_str!(
        "../../../../scripts/lesson-cue-replay/lessons.sql"
    ))
    .bind(covering)
    .bind(model)
    .fetch_all(persist.pool())
    .await?;
    Ok(rows.into_iter().map(Lesson::from_row).collect())
}

pub async fn turns(persist: &PersistHandle, ids: &[i64]) -> anyhow::Result<HashMap<i64, Turn>> {
    let rows: Vec<Turn> = sqlx::query_as(include_str!(
        "../../../../scripts/lesson-cue-replay/turns.sql"
    ))
    .bind(ids)
    .fetch_all(persist.pool())
    .await?;
    Ok(rows.into_iter().map(|turn| (turn.id, turn)).collect())
}

pub async fn requests(
    persist: &PersistHandle,
    turns: &[i64],
) -> anyhow::Result<HashMap<i64, Vec<TurnRequest>>> {
    let rows: Vec<TurnRequest> = sqlx::query_as(include_str!(
        "../../../../scripts/lesson-cue-replay/requests.sql"
    ))
    .bind(turns)
    .fetch_all(persist.pool())
    .await?;
    let mut by_turn: HashMap<i64, Vec<TurnRequest>> = HashMap::new();
    for row in rows {
        by_turn.entry(row.turn_id).or_default().push(row);
    }
    Ok(by_turn)
}

pub async fn turns_between(
    persist: &PersistHandle,
    (since, until): (DateTime<Utc>, DateTime<Utc>),
    accepted: Option<(&[i64], i64)>,
) -> anyhow::Result<Vec<Turn>> {
    let turns = match accepted {
        Some((projects, limit)) => {
            sqlx::query_as(include_str!(
                "../../../../scripts/lesson-cue-replay/accepted.sql"
            ))
            .bind(since)
            .bind(until)
            .bind(projects)
            .bind(limit)
            .fetch_all(persist.pool())
            .await?
        }
        None => {
            sqlx::query_as(include_str!(
                "../../../../scripts/lesson-cue-replay/corrected.sql"
            ))
            .bind(since)
            .bind(until)
            .fetch_all(persist.pool())
            .await?
        }
    };
    Ok(turns)
}

pub async fn supplies(persist: &PersistHandle, pairs: &[Pair]) -> anyhow::Result<Vec<Supply>> {
    let of = |field: fn(&Pair) -> i64| pairs.iter().map(field).collect::<Vec<i64>>();
    let mistakes: Vec<Option<i64>> = pairs.iter().map(Pair::last_request).collect();
    let rows = sqlx::query_as(include_str!(
        "../../../../scripts/lesson-cue-replay/supplied.sql"
    ))
    .bind(of(|pair| pair.turn))
    .bind(of(|pair| pair.lesson))
    .bind(mistakes)
    .fetch_all(persist.pool())
    .await?;
    Ok(rows)
}

pub fn read_pairs(path: &Path) -> anyhow::Result<Vec<Pair>> {
    std::fs::read_to_string(path)
        .with_context(|| path.display().to_string())?
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).with_context(|| line.to_owned()))
        .collect()
}
