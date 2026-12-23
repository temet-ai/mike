use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

use sha2::{Digest, Sha256};
use tokio::sync::Mutex;

use super::holdings::SessionHoldings;
use super::marks::{ChangeMark, LessonOutcome};
use super::outcome;
use super::situation::{
    LessonSituation, Placed, SessionStates, SituationCall, Situations, WantedState, mean_state,
    place,
};
use super::snapshot::{InjectableLesson, LessonAudience, LessonSnapshot};

#[cfg(test)]
#[path = "relevance_tests.rs"]
mod relevance_tests;

#[cfg(test)]
#[path = "relevance_situation_tests.rs"]
mod relevance_situation_tests;

const QUERY_CAPACITY: usize = 128;
const EMBEDS_PER_PASS: usize = 8;
const MAX_QUERY_BYTES: usize = 8192;
const ABSOLUTE_FLOOR: f32 = 0.05;
const RELATIVE_FLOOR: f32 = 0.5;
const SEMANTIC_FLOOR: f32 = 0.40;

#[derive(Debug, Default)]
pub struct LessonRelevance {
    state: Mutex<State>,
    holdings: SessionHoldings,
}

#[derive(Debug, Default)]
struct State {
    model: String,
    pending: VecDeque<(String, String, String)>,
    queries: HashMap<String, Vec<f32>>,
    documents: HashMap<i64, Vec<f32>>,
    vectors_key: Option<VectorsKey>,
    outcomes: outcome::Outcomes,
    situations: Situations,
    states: SessionStates,
}

#[derive(Debug, Default)]
pub struct Pending {
    pub queries: Vec<(String, String, String)>,
    pub states: Vec<WantedState>,
}

#[derive(Debug, Default)]
pub struct Selection<'a> {
    pub chosen: Vec<&'a InjectableLesson>,
    pub below_floor: usize,
    pub situation_held: usize,
    pub over_budget: usize,
    pub best_score: Option<f32>,
    pub floor: Option<f32>,
    pub semantic_ready: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionAudience {
    Operator,
    Unattended,
    Stage { key: String, attended: bool },
}

impl SessionAudience {
    pub fn admits(&self, lesson: &InjectableLesson) -> bool {
        if let Some(LessonAudience::StageRole(role)) = &lesson.audience {
            return matches!(self, Self::Stage { key, .. } if key == role);
        }
        match self {
            Self::Operator | Self::Stage { attended: true, .. } => true,
            Self::Unattended | Self::Stage { .. } => lesson.audience == Some(LessonAudience::Any),
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Operator => "operator",
            Self::Unattended => "unattended",
            Self::Stage { .. } => "stage",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Ask<'q> {
    pub session: &'q str,
    pub query: &'q str,
    pub step: &'q str,
    pub limit: usize,
    pub audience: SessionAudience,
}

struct Cue {
    key: String,
    weights: HashMap<String, f32>,
}

impl Cue {
    fn new(text: &str, documents: &[HashSet<String>]) -> Self {
        Self {
            key: fingerprint(text),
            weights: query_weights(&terms(text), documents),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct VectorsKey {
    pub model_name: String,
    pub fingerprint: ChangeMark,
    pub eligible: HashSet<i64>,
}

impl LessonRelevance {
    pub fn holdings(&self) -> &SessionHoldings {
        &self.holdings
    }

    pub fn select<'a>(
        &self,
        lessons: &[&'a InjectableLesson],
        ask: Ask<'_>,
    ) -> Vec<&'a InjectableLesson> {
        self.select_counted(lessons, ask).chosen
    }

    pub fn select_counted<'a>(
        &self,
        lessons: &[&'a InjectableLesson],
        ask: Ask<'_>,
    ) -> Selection<'a> {
        let Ask {
            session,
            query,
            step,
            limit,
            audience,
        } = ask;
        let key = fingerprint(query);
        let mut state = self.state.try_lock().ok();
        if let Some(state) = state.as_mut() {
            queue_query(state, session, &key, query);
        }
        let documents: Vec<_> = lessons.iter().map(|lesson| terms(&lesson.text)).collect();
        let cues: Vec<Cue> = [query, step]
            .into_iter()
            .filter(|text| !text.is_empty())
            .map(|text| Cue::new(text, &documents))
            .collect();
        let semantic_ready = !cues.is_empty()
            && state
                .as_deref()
                .is_some_and(|state| cues.iter().all(|cue| state.queries.contains_key(&cue.key)));
        let mut ranked: Vec<_> = lessons
            .iter()
            .copied()
            .filter(|lesson| lesson.agent_id.is_none())
            .filter(|lesson| audience.admits(lesson))
            .filter(|lesson| !self.holdings.holds(session, lesson.id, lesson.revision))
            .map(|lesson| (lesson, score(state.as_deref(), &cues, lesson)))
            .collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
        let floor = supply_floor(&cues, &ranked);
        let best_score = ranked.first().map(|(_, relevance)| *relevance);
        let above: Vec<_> = ranked
            .iter()
            .copied()
            .take_while(|(_, relevance)| *relevance >= floor)
            .collect();
        let placed = place(&above, |lesson_id| {
            situation_call(state.as_deref(), session, &key, lesson_id)
        });
        let chosen = within_budget(&placed, limit);
        super::scores::remember_chosen(session, &chosen);
        Selection {
            below_floor: ranked.len() - above.len(),
            situation_held: above.len() - placed.len(),
            over_budget: placed.len() - chosen.len(),
            best_score,
            floor: floor.is_finite().then_some(floor),
            semantic_ready,
            chosen: chosen.into_iter().map(|placed| placed.lesson).collect(),
        }
    }

    pub fn query_ready(&self, session: &str, query: &str) -> bool {
        let Ok(mut state) = self.state.try_lock() else {
            return false;
        };
        let key = fingerprint(query);
        queue_query(&mut state, session, &key, query);
        state.queries.contains_key(&key)
    }

    pub fn is_embedded(&self, text: &str) -> bool {
        !text.is_empty()
            && self
                .state
                .try_lock()
                .is_ok_and(|state| state.queries.contains_key(&fingerprint(text)))
    }

    pub async fn query_to_embed(&self, query: &str) -> Option<(String, String)> {
        let key = fingerprint(query);
        if query.is_empty() || self.state.lock().await.queries.contains_key(&key) {
            return None;
        }
        Some((key, newest_chunks(query)))
    }

    pub fn want_state(&self, session: &str, query: &str, prompt: &str) {
        if query.is_empty() || prompt.trim().is_empty() {
            return;
        }
        if let Ok(mut state) = self.state.try_lock() {
            state.states.want(WantedState::new(session, query, prompt));
        }
    }

    pub async fn note_state(
        &self,
        model: &str,
        wanted: &WantedState,
        prompt: &[f32],
        earlier: &[Vec<f32>],
    ) -> bool {
        let mut state = self.state.lock().await;
        if state.model != model {
            return false;
        }
        let mean = mean_state(prompt, earlier);
        state.states.note(&wanted.session, wanted.key.clone(), mean);
        true
    }

    pub async fn replace_situations(&self, model: &str, rows: Vec<LessonSituation>) {
        let mut state = self.state.lock().await;
        if state.model == model {
            state.situations.replace(rows, Instant::now());
        }
    }

    pub async fn situations_due(&self) -> bool {
        self.state.lock().await.situations.due(Instant::now())
    }

    pub async fn touch_situations(&self) {
        self.state.lock().await.situations.touch(Instant::now());
    }

    pub async fn replace_outcomes(&self, rows: Vec<LessonOutcome>) {
        self.state
            .lock()
            .await
            .outcomes
            .replace(rows, Instant::now());
    }

    pub async fn outcomes_due(&self) -> bool {
        self.state.lock().await.outcomes.due(Instant::now())
    }

    pub async fn touch_outcomes(&self) {
        self.state.lock().await.outcomes.touch(Instant::now());
    }

    pub async fn holds_vectors(&self, key: &VectorsKey) -> bool {
        self.state.lock().await.vectors_key.as_ref() == Some(key)
    }

    pub async fn forget_vectors(&self) {
        let mut state = self.state.lock().await;
        state.documents.clear();
        state.queries.clear();
        state.states.forget();
        state.situations = Situations::default();
        state.vectors_key = None;
    }

    pub async fn take_pending(
        &self,
        model: &str,
        changed: Option<(VectorsKey, HashMap<i64, Vec<f32>>)>,
    ) -> Pending {
        let mut state = self.state.lock().await;
        if state.model != model {
            state.model = model.to_owned();
            state.queries.clear();
            state.states.forget();
            state.situations = Situations::default();
        }
        if let Some((key, documents)) = changed {
            state.documents = documents;
            state.vectors_key = Some(key);
        }
        let count = state.pending.len().min(EMBEDS_PER_PASS);
        Pending {
            queries: state.pending.drain(..count).collect(),
            states: state.states.take_wanted(EMBEDS_PER_PASS),
        }
    }

    pub async fn cache_query(
        &self,
        current_model: &str,
        model: &str,
        key: String,
        vector: Vec<f32>,
    ) -> bool {
        let mut state = self.state.lock().await;
        if current_model != model {
            return false;
        }
        if state.queries.len() >= QUERY_CAPACITY
            && let Some(oldest) = state.queries.keys().next().cloned()
        {
            state.queries.remove(&oldest);
        }
        state.queries.insert(key, vector);
        true
    }
}

fn queue_query(state: &mut State, session: &str, key: &str, query: &str) {
    if query.is_empty()
        || state.queries.contains_key(key)
        || state.pending.iter().any(|(_, pending, _)| pending == key)
        || state.pending.len() >= QUERY_CAPACITY
    {
        return;
    }
    state
        .pending
        .push_back((session.to_owned(), key.to_owned(), newest_chunks(query)));
}

fn newest_chunks(query: &str) -> String {
    let mut chunks: Vec<_> = crate::analysis::embeddings::chunk_text(query, MAX_QUERY_BYTES / 8)
        .into_iter()
        .rev()
        .take(8)
        .collect();
    chunks.reverse();
    chunks.join("\n")
}

fn situation_call(
    state: Option<&State>,
    session: &str,
    key: &str,
    lesson_id: i64,
) -> SituationCall {
    state
        .and_then(|s| Some((&s.situations, s.states.of(session, key)?)))
        .map_or(SituationCall::Text, |(situations, now)| {
            situations.score(lesson_id, now)
        })
}

fn within_budget<'a>(placed: &[Placed<'a>], limit: usize) -> Vec<Placed<'a>> {
    let mut remaining = 6000usize;
    placed
        .iter()
        .copied()
        .filter(|placed| {
            let bytes = placed.lesson.text.len();
            if bytes > remaining {
                return false;
            }
            remaining -= bytes;
            true
        })
        .take(limit)
        .collect()
}

fn supply_floor(cues: &[Cue], ranked: &[(&InjectableLesson, f32)]) -> f32 {
    if cues.is_empty() {
        return f32::NEG_INFINITY;
    }
    let best = ranked.first().map_or(0.0, |(_, relevance)| *relevance);
    ABSOLUTE_FLOOR.max(best * RELATIVE_FLOOR)
}

pub(super) fn fingerprint(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn terms(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.len() > 2)
        .map(str::to_lowercase)
        .filter(|word| {
            !matches!(
                word.as_str(),
                "the" | "and" | "for" | "that" | "this" | "with" | "you" | "are"
            )
        })
        .collect()
}

fn query_weights(query: &HashSet<String>, documents: &[HashSet<String>]) -> HashMap<String, f32> {
    query
        .iter()
        .map(|word| {
            let frequency = documents
                .iter()
                .filter(|words| words.contains(word))
                .count();
            let weight = ((documents.len() as f32 + 1.0) / (frequency as f32 + 1.0)).ln() + 0.1;
            (word.clone(), weight)
        })
        .collect()
}

fn score(state: Option<&State>, cues: &[Cue], lesson: &InjectableLesson) -> f32 {
    let words = terms(&lesson.text);
    let best = cues
        .iter()
        .map(|cue| matched(state, cue, &words, lesson.id))
        .fold(0.0, f32::max);
    best * state.map_or(1.0, |s| s.outcomes.weight(lesson.id))
}

fn matched(state: Option<&State>, cue: &Cue, words: &HashSet<String>, lesson_id: i64) -> f32 {
    let matching: f32 = cue
        .weights
        .iter()
        .filter(|(word, _)| words.contains(*word))
        .map(|(_, weight)| weight)
        .sum();
    let total: f32 = cue.weights.values().sum();
    let lexical = matching / total.max(1.0) / (1.0 + words.len() as f32 / 40.0);
    let semantic = state
        .and_then(|s| Some((s.queries.get(&cue.key)?, s.documents.get(&lesson_id)?)))
        .map(|(query, document)| cosine(query, document));
    match semantic {
        Some(meaning) if meaning >= SEMANTIC_FLOOR => lexical + meaning,
        Some(_) => 0.0,
        None => lexical,
    }
}

pub fn eligible_ids(snapshot: &LessonSnapshot) -> HashSet<i64> {
    snapshot
        .by_project
        .values()
        .flatten()
        .chain(snapshot.shared.iter())
        .map(|l| l.id)
        .collect()
}

pub(super) fn cosine(left: &[f32], right: &[f32]) -> f32 {
    if left.len() != right.len() {
        return 0.0;
    }
    let dot: f32 = left.iter().zip(right).map(|(a, b)| a * b).sum();
    let norm =
        (left.iter().map(|v| v * v).sum::<f32>() * right.iter().map(|v| v * v).sum::<f32>()).sqrt();
    if norm > 0.0 { dot / norm } else { 0.0 }
}
