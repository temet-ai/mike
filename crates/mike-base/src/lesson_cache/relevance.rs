use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use arc_swap::{ArcSwap, ArcSwapOption};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;

use super::facts::{Facts, considered};
use super::fit_cost;
use super::fit_in_use::FitInUse;
use super::holdings::SessionHoldings;
use super::marks::ChangeMark;
use super::outcome;
use super::selection_model::ActiveSelection;
use super::session_audience::SessionAudience;
use super::situation::{
    Placed, SessionStates, Situations, StateNow, WantedState, best_probability, judged, sorted,
};
use super::snapshot::{InjectableLesson, LessonSnapshot, Repeats};
use super::supply_hold;
use super::wording::{Wording, query_weights};

#[cfg(test)]
#[path = "relevance_tests.rs"]
mod relevance_tests;

#[cfg(test)]
#[path = "relevance_situation_tests.rs"]
mod relevance_situation_tests;

#[cfg(test)]
#[path = "relevance_use_tests.rs"]
mod relevance_use_tests;

pub const MOST_BYTES: usize = 6000;

const QUERY_CAPACITY: usize = 128;
const EMBEDS_PER_PASS: usize = 8;
const MAX_QUERY_BYTES: usize = 8192;
const ABSOLUTE_FLOOR: f32 = 0.05;
const RELATIVE_FLOOR: f32 = 0.5;
const NEAREST_BELOW_FLOOR: usize = 3;

#[derive(Debug, Default)]
pub struct LessonRelevance {
    pub(super) state: Mutex<State>,
    holdings: SessionHoldings,
    model: FitInUse,
    on_trial: FitInUse,
    shares: ArcSwapOption<DrawShares>,
    pub(super) provable: ArcSwap<HashSet<i64>>,
}

#[derive(Debug, Default)]
pub(super) struct State {
    pub(super) model: String,
    pending: VecDeque<(String, String, String)>,
    pub(super) queries: HashMap<String, Vec<f32>>,
    pub(super) documents: HashMap<i64, Vec<f32>>,
    vectors_key: Option<VectorsKey>,
    pub(super) outcomes: outcome::Outcomes,
    pub(super) situations: Situations,
    pub(super) states: SessionStates,
}

#[derive(Debug, Default)]
pub struct Pending {
    pub queries: Vec<(String, String, String)>,
    pub states: Vec<WantedState>,
}

#[derive(Debug, Default)]
pub struct Selection<'a> {
    pub chosen: Vec<&'a InjectableLesson>,
    pub considered: Vec<Considered<'a>>,
    pub below_floor: usize,
    pub situation_held: usize,
    pub unlikely: usize,
    pub over_budget: usize,
    pub best_score: Option<f32>,
    pub best_probability: Option<f32>,
    pub floor: Option<f32>,
    pub semantic_ready: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DrawShares {
    pub held_from_a_person: f64,
    pub held_from_a_program: f64,
    pub below_the_match: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftAt {
    Chosen,
    BelowFloor,
    SituationHeld,
    Unlikely,
    OverBudget,
}

#[derive(Debug, Clone, Copy)]
pub struct Considered<'a> {
    pub placed: Placed<'a>,
    pub left_at: LeftAt,
}

#[derive(Debug, Clone)]
pub struct Ask<'q> {
    pub session: &'q str,
    pub query: &'q str,
    pub limit: usize,
    pub audience: SessionAudience,
    pub topic_only: Option<&'q HashSet<i64>>,
    pub program: bool,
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
        self.select_distinct(lessons, ask, &Repeats::new())
    }

    pub fn select_distinct<'a>(
        &self,
        lessons: &[&'a InjectableLesson],
        ask: Ask<'_>,
        repeats: &Repeats,
    ) -> Selection<'a> {
        let key = fingerprint(ask.query);
        let mut state = self.state.try_lock().ok();
        if let Some(state) = state.as_mut() {
            queue_query(state, ask.session, &key, ask.query);
        }
        let provable = self.provable.load();
        let facts = Facts {
            provable: &provable,
            state: state.as_deref(),
            key: &key,
            wording: Wording::of(ask.query),
            ask: &ask,
        };
        let ranked = self.ranked(lessons, &facts);
        let floor = supply_floor(ask.query, &ranked);
        let passing = ranked
            .iter()
            .take_while(|(_, relevance)| *relevance >= floor)
            .count();
        let (above, below) = ranked.split_at(passing);
        let now = Instant::now();
        let model = self.model.at(now);
        let judge = |rows| judged(model.as_deref(), rows, |lesson| facts.known(lesson));
        let found = sorted(judge(above), ask.topic_only);
        let probability = best_probability(&found.likely, ask.topic_only)
            .into_iter()
            .chain(best_probability(&found.unlikely, ask.topic_only))
            .reduce(f32::max);
        let distinct = newest_of_each_rule(&found.likely, repeats);
        let chosen = within_budget(&distinct, ask.limit);
        super::scores::remember_chosen(ask.session, &chosen);
        let nearest = below.get(..below.len().min(NEAREST_BELOW_FLOOR));
        let nearest = nearest.filter(|_| floor.is_finite()).unwrap_or_default();
        let selection = Selection {
            below_floor: below.len(),
            situation_held: found.situation_held.len(),
            unlikely: found.unlikely.len(),
            over_budget: found.likely.len() - chosen.len(),
            best_score: ranked.first().map(|(_, relevance)| *relevance),
            best_probability: probability,
            floor: floor.is_finite().then_some(floor),
            semantic_ready: facts.semantic_ready(),
            considered: considered(&found, &chosen, judge(nearest)),
            chosen: chosen.into_iter().map(|placed| placed.lesson).collect(),
        };
        if let Some(fit) = self.on_trial.at(now).or(model) {
            fit_cost::time(&fit, &selection.considered, ask.topic_only);
        }
        selection
    }

    fn ranked<'a>(
        &self,
        lessons: &[&'a InjectableLesson],
        facts: &Facts<'_, '_>,
    ) -> Vec<(&'a InjectableLesson, f32)> {
        let weights = query_weights(
            facts.wording.terms(),
            lessons.iter().map(|lesson| lesson.text.as_str()),
        );
        let supplies = supply_hold::supplies(facts.ask.session);
        let mut ranked: Vec<_> = lessons
            .iter()
            .copied()
            .filter(|lesson| lesson.agent_id.is_none())
            .filter(|lesson| facts.ask.audience.admits(lesson))
            .filter_map(|lesson| {
                let fade = self.standing(&supplies, lesson).factor()?;
                Some((lesson, facts.score(&weights, lesson) * fade as f32))
            })
            .collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
        ranked
    }

    pub fn query_ready(&self, session: &str, query: &str) -> bool {
        let Ok(mut state) = self.state.try_lock() else {
            return false;
        };
        let key = fingerprint(query);
        queue_query(&mut state, session, &key, query);
        state.queries.contains_key(&key)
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
        let now = StateNow::of(prompt, earlier);
        state.states.note(&wanted.session, wanted.key.clone(), now);
        true
    }

    pub fn replace_model(&self, model: Option<ActiveSelection>) {
        self.model.confirm(model, Instant::now());
    }

    pub fn replace_candidate(&self, candidate: Option<ActiveSelection>) {
        self.on_trial.confirm(candidate, Instant::now());
    }

    #[cfg(test)]
    fn fit_on_trial(&self) -> Option<i64> {
        self.on_trial.at(Instant::now()).map(|fit| fit.fit_id)
    }

    pub fn replace_provable(&self, lessons: HashSet<i64>) {
        self.provable.store(Arc::new(lessons));
    }

    pub fn replace_shares(&self, shares: DrawShares) {
        self.shares.store(Some(Arc::new(shares)));
    }

    pub fn shares(&self) -> DrawShares {
        self.shares.load().as_deref().copied().unwrap_or_default()
    }

    pub fn prompt_match(&self, session: &str, query: &str, lesson_id: i64) -> Option<f32> {
        let state = self.state.try_lock().ok()?;
        let now = state.states.of(session, &fingerprint(query))?;
        Some(cosine(&now.prompt, state.documents.get(&lesson_id)?))
    }

    pub(super) async fn meanings(
        &self,
        query: &str,
        lessons: &[&InjectableLesson],
    ) -> Option<HashMap<i64, f32>> {
        let state = self.state.lock().await;
        let query = state.queries.get(&fingerprint(query))?;
        let matched = |lesson: &&InjectableLesson| {
            let document = state.documents.get(&lesson.id)?;
            Some((lesson.id, cosine(query, document)))
        };
        Some(lessons.iter().filter_map(matched).collect())
    }

    pub fn fit_in_force(&self) -> Option<i64> {
        self.model.at(Instant::now()).map(|model| model.fit_id)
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

pub(super) fn newest_of_each_rule<'a>(likely: &[Placed<'a>], repeats: &Repeats) -> Vec<Placed<'a>> {
    let newer_than = |older: &InjectableLesson| {
        let newer = repeats.get(&older.id)?;
        likely
            .iter()
            .filter(|other| newer.contains(&other.lesson.id))
            .filter(|other| older.situational || !other.lesson.situational)
            .max_by_key(|other| other.lesson.id)
    };
    let mut taken = HashSet::new();
    likely
        .iter()
        .map(|placed| {
            let mut newest = placed;
            while let Some(newer) = newer_than(newest.lesson) {
                newest = newer;
            }
            *newest
        })
        .filter(|placed| taken.insert(placed.lesson.id))
        .collect()
}

pub(super) fn within_budget<'a>(placed: &[Placed<'a>], limit: usize) -> Vec<Placed<'a>> {
    let mut remaining = MOST_BYTES;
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

fn supply_floor(query: &str, ranked: &[(&InjectableLesson, f32)]) -> f32 {
    if query.is_empty() {
        return f32::INFINITY;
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
