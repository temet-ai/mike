use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use dashmap::DashMap;
use serde_json::{Value, json};
use uuid::Uuid;

use super::*;
use crate::api::labels_kept::labels_are_kept;
use crate::llm::decisions::point::{Asked, Decider, noul};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ByRule, ItemEffect, LEARNING, Trace};
use crate::llm::decisions::{Answer, Question};
use crate::project_pairs::decided::known_to_differ;
use crate::project_pairs::offers::{self, Offer};
use crate::project_pairs::rules::{self, Settled};
use crate::project_pairs::samples;
use crate::store::persistence::project_merge_candidates::MergeCandidate;
use crate::store::persistence::web_repo::WebPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub(crate) const POINT: &str = "project_merge";
pub(crate) const QUESTION_SET: &str = "project_merge_v1";
pub(crate) const SAME: &str = "same";
pub(crate) const CONSUMER: &str = "project_list";
const SUGGEST_AT: f64 = 0.7;
const HELD_BACK: &str = "held_back_for_a_blind_check";
const CANDIDATE_PROJECTS: i64 = 200;
const MAX_PAIRS: usize = 40;
const MAX_ASKS_PER_READ: usize = 12;
const ASK_FOR: Duration = Duration::from_secs(10);
const REMEMBER_FOR: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Serialize, PartialEq)]
pub(crate) struct Suggestion {
    pub(crate) source_path: String,
    pub(crate) target_uuid: Uuid,
    pub(crate) target_path: String,
    pub(crate) probability: f64,
    pub(crate) because: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Suggestions {
    pub(crate) layer: &'static str,
    pub(crate) suggestions: Vec<Suggestion>,
    pub(crate) held_back: usize,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct SuggestionsQuery {
    #[serde(default)]
    pub(crate) include_held: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Found {
    pub(crate) offers: Vec<Offer>,
    pub(crate) held_back: usize,
}

#[derive(Clone, Copy)]
pub(crate) struct Pair<'a> {
    pub(crate) source: &'a MergeCandidate,
    pub(crate) target: &'a MergeCandidate,
    pub(crate) is_held: bool,
}

impl Pair<'_> {
    fn key(&self) -> String {
        rules::pair_key(self.source.project_uuid, self.target.project_uuid)
    }
}

fn oriented<'a>(a: &'a MergeCandidate, b: &'a MergeCandidate) -> Pair<'a> {
    let a_is_a_folder_of_b = rules::is_worktree_of(&a.project_path, &b.project_path);
    let b_is_a_folder_of_a = rules::is_worktree_of(&b.project_path, &a.project_path);
    let a_is_the_target = b_is_a_folder_of_a || (!a_is_a_folder_of_b && a.last_seen >= b.last_seen);
    if a_is_the_target {
        Pair {
            source: b,
            target: a,
            is_held: false,
        }
    } else {
        Pair {
            source: a,
            target: b,
            is_held: false,
        }
    }
}

pub(crate) fn pairs<'a>(
    candidates: &'a [MergeCandidate],
    known_to_differ: &HashSet<String>,
) -> Vec<Pair<'a>> {
    let mut found = Vec::new();
    for (at, a) in candidates.iter().enumerate() {
        for b in &candidates[at + 1..] {
            let strength = rules::strength(a, b);
            if strength > 0
                && !known_to_differ.contains(&rules::pair_key(a.project_uuid, b.project_uuid))
            {
                found.push((strength, oriented(a, b)));
            }
        }
    }
    found.sort_by_key(|(strength, _)| std::cmp::Reverse(*strength));
    found.truncate(MAX_PAIRS);
    found.into_iter().map(|(_, pair)| pair).collect()
}

fn described(project: &MergeCandidate) -> Value {
    json!({
        "path": project.project_path,
        "display_name": project.display_name,
        "git_remotes": project.origin_urls,
        "last_seen": project.last_seen,
    })
}

pub(crate) fn questions() -> BTreeMap<String, Question> {
    BTreeMap::from([(
        SAME.to_owned(),
        noul(
            "Two projects were captured from different working folders. Are they the same repository, one being a worktree, a copy or a differently named folder of the other?",
            "They are the same repository.",
            "They are different repositories.",
        ),
    )])
}

pub(crate) fn facts(source: &MergeCandidate, target: &MergeCandidate) -> Value {
    json!({"project_a": described(source), "project_b": described(target)})
}

fn state(pair: &Pair<'_>) -> Value {
    let mut state = facts(pair.source, pair.target);
    state[LEARNING] = json!({ SAME: rules::numbers(pair.source, pair.target) });
    state
}

fn subject_of(pair: &Pair<'_>) -> DecisionSubject {
    DecisionSubject {
        project_id: Some(pair.target.id),
        trace: Trace {
            subject_key: Some(pair.key()),
            group_key: Some(rules::family(pair.source, pair.target)),
            feature_version: Some(rules::VERSION.to_owned()),
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

fn effect_of(attempt_id: Option<Uuid>, would_suggest: bool, is_held: bool) -> ItemEffect {
    let suggested = would_suggest && !is_held;
    ItemEffect {
        effective: Some(json!(would_suggest)),
        overridden_by: is_held.then(|| HELD_BACK.to_owned()),
        destination: attempt_id
            .filter(|_| suggested)
            .map(|attempt| attempt.to_string()),
        ..ItemEffect::new(SAME, CONSUMER, if suggested { "suggest" } else { "none" })
    }
}

async fn mark(decider: &Decider, asked: &Asked, pair: &Pair<'_>, probability: Option<f64>) {
    let would_suggest = probability.is_some_and(|p| p >= SUGGEST_AT) && decider.applies();
    let is_listed = would_suggest && !pair.is_held;
    let applied = if is_listed { "suggested" } else { "none" };
    let composed = asked.composed(json!({
        "score": probability.unwrap_or(1.0),
        "source_project_id": pair.source.id,
        "target_project_id": pair.target.id,
    }));
    let effect = effect_of(asked.attempt_id, would_suggest, pair.is_held);
    decider
        .mark_items(asked, composed, applied, &[effect])
        .await;
}

pub(crate) fn compose(asked: &Asked) -> Option<f64> {
    if asked.failed() {
        return None;
    }
    asked.noul(SAME)
}

pub(crate) fn effective(answers: &BTreeMap<String, Answer>, _ask: &Value) -> Option<String> {
    let probability = compose(&Asked::answered(answers.clone()))?;
    Some((probability >= SUGGEST_AT).to_string())
}

type PairKey = (Uuid, Uuid);

struct Remembered {
    at: Instant,
    probability: Option<f64>,
    asker: String,
    attempt_id: Option<Uuid>,
    was_held: bool,
}

impl Remembered {
    fn now(probability: Option<f64>, asker: String, asked: &Asked, was_held: bool) -> Self {
        Self {
            at: Instant::now(),
            probability,
            asker,
            attempt_id: asked.attempt_id,
            was_held,
        }
    }
}

fn remembered() -> &'static DashMap<PairKey, Remembered> {
    static MEMORY: OnceLock<DashMap<PairKey, Remembered>> = OnceLock::new();
    MEMORY.get_or_init(DashMap::new)
}

async fn recorded(decider: &Decider, pair: &Pair<'_>) -> Option<(Asked, f64)> {
    let asked = decider
        .reuse(
            QUESTION_SET,
            &state(pair),
            &questions(),
            &subject_of(pair),
            REMEMBER_FOR,
        )
        .await?;
    let probability = compose(&asked)?;
    mark(decider, &asked, pair, Some(probability)).await;
    Some((asked, probability))
}

async fn by_rule(decider: &Decider, pair: &Pair<'_>, rule: &'static str) {
    let pair_key = (pair.source.project_uuid, pair.target.project_uuid);
    let asker = format!("{}/{rule}", rules::VERSION);
    let is_known = remembered()
        .get(&pair_key)
        .is_some_and(|known| known.asker == asker);
    if is_known {
        return;
    }
    let answer = Answer::Noul {
        noul: 1.0,
        confidence: None,
    };
    let by = ByRule {
        rule,
        answers: BTreeMap::from([(SAME.to_owned(), answer)]),
    };
    let subject = subject_of(pair);
    let asked = decider.settled_by_rule(QUESTION_SET, &state(pair), &questions(), &subject, by);
    remembered().insert(pair_key, Remembered::now(Some(1.0), asker, &asked, false));
    mark(decider, &asked, pair, Some(1.0)).await;
}

async fn known(decider: &Decider, pair: &Pair<'_>) -> Option<Option<f64>> {
    let pair_key = (pair.source.project_uuid, pair.target.project_uuid);
    let asker = decider.answerer_revision(QUESTION_SET);
    if let Some(known) = remembered().get(&pair_key)
        && known.asker == asker
        && known.was_held == pair.is_held
        && known.at.elapsed() < REMEMBER_FOR
    {
        return Some(known.probability);
    }
    let (asked, probability) = recorded(decider, pair).await?;
    let known = Remembered::now(Some(probability), asker, &asked, pair.is_held);
    remembered().insert(pair_key, known);
    Some(Some(probability))
}

pub(crate) struct Reply {
    pub(crate) probability: Option<f64>,
    pub(crate) next_would_fail: bool,
}

async fn ask(
    decider: Decider,
    (source, target): (MergeCandidate, MergeCandidate),
    is_held: bool,
) -> Reply {
    let pair = Pair {
        source: &source,
        target: &target,
        is_held,
    };
    let asked = decider
        .ask(
            QUESTION_SET,
            state(&pair),
            questions(),
            subject_of(&pair),
            json!({"suggest_at": SUGGEST_AT}),
        )
        .await;
    let probability = compose(&asked);
    mark(&decider, &asked, &pair, probability).await;
    if !asked.failed() {
        let asker = decider.answerer_revision(QUESTION_SET);
        remembered().insert(
            (source.project_uuid, target.project_uuid),
            Remembered::now(probability, asker, &asked, is_held),
        );
    }
    Reply {
        probability,
        next_would_fail: asked.next_would_fail(),
    }
}

pub(crate) async fn replies_until<T, F>(
    until: tokio::time::Instant,
    waiting: Vec<T>,
    ask: impl Fn(&T) -> F,
) -> Vec<(T, f64)>
where
    F: Future<Output = Reply> + Send + 'static,
{
    let mut replies = Vec::new();
    for item in waiting.into_iter().take(MAX_ASKS_PER_READ) {
        if tokio::time::Instant::now() >= until {
            break;
        }
        let asking = tokio::spawn(ask(&item));
        let Ok(Ok(reply)) = tokio::time::timeout_at(until, asking).await else {
            break;
        };
        if let Some(probability) = reply.probability {
            replies.push((item, probability));
        }
        if reply.next_would_fail {
            break;
        }
    }
    replies
}

fn offer(pair: &Pair<'_>, probability: f64, because: Option<String>) -> Option<Offer> {
    if probability < SUGGEST_AT || pair.is_held {
        return None;
    }
    let (source, target) = (pair.source.project_uuid, pair.target.project_uuid);
    let answer = remembered().get(&(source, target))?;
    Some(Offer {
        suggestion: Suggestion {
            source_path: pair.source.project_path.clone(),
            target_uuid: target,
            target_path: pair.target.project_path.clone(),
            probability,
            because,
        },
        pair_key: pair.key(),
        version: format!("{QUESTION_SET}/{}", answer.asker),
        attempt_id: answer.attempt_id,
    })
}

fn one_answerer(decider: &Decider, open: &[Pair<'_>]) -> Decider {
    let questions = questions();
    let states: Vec<Value> = open.iter().map(state).collect();
    decider.one_answerer(QUESTION_SET, states.iter().map(|state| (state, &questions)))
}

pub(crate) async fn suggest(
    decider: &Decider,
    candidates: &[MergeCandidate],
    known_to_differ: &HashSet<String>,
) -> Result<Found, PersistError> {
    let until = tokio::time::Instant::now() + ASK_FOR;
    let mut answered = Vec::new();
    let mut waiting = Vec::new();
    let mut found = Vec::new();
    let mut open = Vec::new();
    for pair in pairs(candidates, known_to_differ) {
        if let Some(Settled::Same { rule, because }) = rules::settled(pair.source, pair.target) {
            by_rule(decider, &pair, rule).await;
            found.extend(offer(&pair, 1.0, Some(because)));
        } else {
            open.push(pair);
        }
    }
    let keys: Vec<String> = open.iter().map(Pair::key).collect();
    let held = samples::held_among(decider.persist(), &keys).await?;
    for (pair, key) in open.iter_mut().zip(&keys) {
        pair.is_held = held.contains(key);
    }
    let decider = &one_answerer(decider, &open);
    for pair in open {
        match known(decider, &pair).await {
            Some(probability) => answered.extend(probability.map(|p| (pair, p))),
            None => waiting.push(pair),
        }
    }
    let replies = replies_until(until, waiting, |pair| {
        let both = (pair.source.clone(), pair.target.clone());
        ask(decider.clone(), both, pair.is_held)
    });
    answered.extend(replies.await);
    found.extend(
        answered
            .iter()
            .filter_map(|(pair, probability)| offer(pair, *probability, None)),
    );
    found.sort_by(|a, b| {
        b.suggestion
            .probability
            .total_cmp(&a.suggestion.probability)
    });
    Ok(Found {
        offers: found,
        held_back: held.len(),
    })
}

async fn sent(state: &AppState, persist: &PersistHandle, found: Found) -> Response {
    if let Err(error) = offers::keep(persist, &found.offers).await {
        return persist_error_response(error);
    }
    let confirming = persist.clone();
    state.tracker().spawn(async move {
        if let Err(error) = offers::confirm_offered(&confirming).await {
            tracing::warn!(%error, "project_merge: a sent suggestion could not be confirmed yet");
        }
    });
    Json(Suggestions {
        layer: "on",
        held_back: found.held_back,
        suggestions: found
            .offers
            .into_iter()
            .map(|offer| offer.suggestion)
            .collect(),
    })
    .into_response()
}

async fn compared(
    decider: &Decider,
    persist: &PersistHandle,
    include_held: bool,
) -> Result<Found, PersistError> {
    if include_held {
        samples::release(persist).await?;
    }
    let (candidates, differ) = tokio::try_join!(
        persist.web().merge_candidates(CANDIDATE_PROJECTS),
        known_to_differ(persist),
    )?;
    suggest(decider, &candidates, &differ).await
}

pub(crate) async fn get_project_merge_suggestions(
    State(state): State<AppState>,
    Query(query): Query<SuggestionsQuery>,
) -> Response {
    let Some(persist) = state.persist.as_ref() else {
        return persist_unavailable_response();
    };
    let decider = state
        .decider(POINT)
        .filter(|decider| decider.applies() && labels_are_kept(persist).is_ok());
    let Some(decider) = decider else {
        return Json(Suggestions {
            layer: "off",
            suggestions: Vec::new(),
            held_back: 0,
        })
        .into_response();
    };
    match compared(&decider, persist, query.include_held).await {
        Ok(found) => sent(&state, persist, found).await,
        Err(error) => persist_error_response(error),
    }
}

#[cfg(test)]
#[path = "project_merge_suggest_tests.rs"]
mod tests;
