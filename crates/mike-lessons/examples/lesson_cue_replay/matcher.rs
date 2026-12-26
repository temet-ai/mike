use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::pin::pin;
use std::sync::Arc;

use anyhow::Context as _;
use futures::stream::{self, StreamExt as _, TryStreamExt as _};
use mike_lessons::analysis::embeddings::EmbeddingService;
use mike_lessons::lesson_cache::marks::ChangeMark;
use mike_lessons::lesson_cache::relevance::{Ask, LessonRelevance, VectorsKey};
use mike_lessons::lesson_cache::{InjectableLesson, SessionAudience};
use mike_lessons::reminders::session_lessons_query::conversation_ask;
use mike_lessons::store::RequestStore;
use mike_lessons::store::models::InterceptedRequest;
use mike_lessons::store::persistence::PersistHandle;
use mike_lessons::store::persistence::reconstruct::ServedBody;
use mike_lessons::store::retention::RetentionPolicy;
use tokio::sync::RwLock;

use super::data::{Lesson, Turn, TurnRequest};
use super::steps::{StepTexts, captured_call, step_texts};

const READS_AT_ONCE: usize = 4;
const QUERY_PROMPTS: usize = 3;
const RANKED: usize = 3;
const MODEL: &str = "replay";
const EMBED_HELP: &str = "the embedding service gave no vector; --words-only leaves it out, \
--allow-remote lets one on another machine have the replayed prompts and commands if mike's settings allow it too";

pub struct Replay {
    pub persist: PersistHandle,
    pub embedder: Option<EmbeddingService>,
    pub limit: usize,
    pub lessons: Vec<Lesson>,
}

pub struct Asked {
    is_tool_loop: bool,
    prompts: String,
    step: String,
    steps: String,
}

type Query = fn(&Asked) -> String;
pub type Column = (usize, usize);

pub const QUERIES: [(&str, Query); 4] = [
    ("the last three prompts", |asked| asked.prompts.clone()),
    ("the latest tool step", |asked| asked.step.clone()),
    ("every step since the prompt", |asked| asked.steps.clone()),
    ("prompts and latest step, as one text", |asked| {
        continued(&asked.prompts, asked.step.clone())
    }),
];

#[derive(Default)]
pub struct Seen {
    pub requests: usize,
    pub tool_steps: usize,
    pub mistake_named: bool,
    pub ranks: BTreeMap<Column, usize>,
    pub given: BTreeSet<Column>,
    pub passed: BTreeMap<Column, usize>,
}

struct Loaded {
    request: TurnRequest,
    captured: Option<InterceptedRequest>,
    body: Option<ServedBody>,
}

async fn loaded(persist: &PersistHandle, request: TurnRequest) -> anyhow::Result<Loaded> {
    let id = u64::try_from(request.request_id)?;
    let captured = persist.fetch_request_by_id(id).await?;
    let body = persist.fetch_request_body_by_id(id).await?;
    Ok(Loaded {
        request,
        captured,
        body,
    })
}

impl Replay {
    fn pool(&self, turn: &Turn, covering: Option<i64>) -> Vec<&Lesson> {
        self.lessons
            .iter()
            .filter(|lesson| lesson.offered_to(turn) || Some(lesson.injectable.id) == covering)
            .collect()
    }

    async fn asked(&self, requests: &[TurnRequest], session: &str) -> anyhow::Result<Vec<Asked>> {
        let mut loading = pin!(
            stream::iter(requests.to_vec())
                .map(|request| loaded(&self.persist, request))
                .buffered(READS_AT_ONCE)
        );
        let store = RequestStore::new(RetentionPolicy::default());
        let store = Arc::new(RwLock::new(store));
        let mut asked = Vec::new();
        let mut steps = String::new();
        let mut calls = Vec::new();
        while let Some(Loaded {
            request,
            captured,
            body,
        }) = loading.try_next().await?
        {
            if let Some(body) = body.filter(|_| request.in_turn) {
                let earlier = RequestStore::earlier_prompts(&store, session, QUERY_PROMPTS).await;
                let StepTexts {
                    newest,
                    since_prompt,
                } = step_texts(&body.bytes, &calls);
                steps = continued(&steps, since_prompt);
                asked.push(Asked {
                    is_tool_loop: request.is_tool_loop,
                    prompts: conversation_ask(&body.bytes, &earlier).query,
                    step: newest,
                    steps: steps.clone(),
                });
            }
            if let Some(captured) = captured {
                calls.extend(captured.tool_calls.iter().cloned());
                store.write().await.hold_prompt(&captured);
            }
        }
        Ok(asked)
    }

    async fn with_vectors(&self, pool: &[&Lesson]) -> LessonRelevance {
        let relevance = LessonRelevance::default();
        let documents: HashMap<i64, Vec<f32>> = pool
            .iter()
            .filter_map(|lesson| Some((lesson.injectable.id, lesson.vector.clone()?)))
            .collect();
        let key = VectorsKey {
            model_name: MODEL.to_owned(),
            fingerprint: ChangeMark {
                generation: 0,
                expired: 0,
            },
            eligible: documents.keys().copied().collect(),
        };
        relevance.take_pending(MODEL, Some((key, documents))).await;
        relevance
    }

    async fn embed(&self, relevance: &LessonRelevance, text: &str) -> anyhow::Result<()> {
        let Some(embedder) = &self.embedder else {
            return Ok(());
        };
        if let Some((key, text)) = relevance.query_to_embed(text).await {
            let vector = embedder.embed_query(&text).await.context(EMBED_HELP)?;
            relevance.cache_query(MODEL, MODEL, key, vector).await;
        }
        Ok(())
    }

    pub async fn turn(
        &self,
        turn: &Turn,
        requests: &[TurnRequest],
        covering: Option<i64>,
    ) -> anyhow::Result<Seen> {
        let asked = self.asked(requests, &turn.session).await?;
        let pool = self.pool(turn, covering);
        let with_vectors = self.with_vectors(&pool).await;
        let everything: Vec<&InjectableLesson> =
            pool.iter().map(|lesson| &lesson.injectable).collect();
        let words = LessonRelevance::default();
        let mut given: HashMap<Column, HashSet<i64>> = HashMap::new();
        let mut seen = Seen {
            requests: asked.len(),
            ..Seen::default()
        };
        for request in &asked {
            seen.tool_steps += usize::from(request.is_tool_loop);
            for (query, (_, text_of)) in QUERIES.iter().enumerate() {
                let text = text_of(request);
                self.embed(&with_vectors, &text).await?;
                for (scoring, relevance) in [&with_vectors, &words].into_iter().enumerate() {
                    let at = (query, scoring);
                    let given = given.entry(at).or_default();
                    let left: Vec<&InjectableLesson> = everything
                        .iter()
                        .copied()
                        .filter(|lesson| !given.contains(&lesson.id))
                        .collect();
                    let pick = |from: &[&InjectableLesson], limit| {
                        picked(relevance, from, &turn.session, &text, limit)
                    };
                    let now_given = pick(&left, self.limit);
                    seen.rank(at, &pick(&everything, self.limit.max(RANKED)), covering);
                    seen.give(at, &now_given, covering, request.is_tool_loop);
                    given.extend(now_given);
                }
            }
        }
        Ok(seen)
    }
}

impl Seen {
    fn rank(&mut self, at: Column, ranked: &[i64], covering: Option<i64>) {
        if let Some(rank) = covering.and_then(|id| ranked.iter().position(|ranked| *ranked == id)) {
            let best = self.ranks.entry(at).or_insert(rank);
            *best = rank.min(*best);
        }
    }

    fn give(&mut self, at: Column, given: &[i64], covering: Option<i64>, is_tool_loop: bool) {
        if covering.is_some_and(|id| given.contains(&id)) {
            self.given.insert(at);
        }
        if is_tool_loop && !given.is_empty() {
            *self.passed.entry(at).or_default() += 1;
        }
    }
}

pub async fn calls_made(
    persist: &PersistHandle,
    requests: &[TurnRequest],
) -> anyhow::Result<Vec<(i64, Vec<String>)>> {
    let mut made = Vec::new();
    for request in requests.iter().filter(|request| request.in_turn) {
        let captured = persist
            .fetch_request_by_id(u64::try_from(request.request_id)?)
            .await?;
        let calls = captured
            .map(|captured| captured.tool_calls)
            .unwrap_or_default();
        made.push((
            request.request_id,
            calls.iter().map(captured_call).collect(),
        ));
    }
    Ok(made)
}

fn continued(earlier: &str, now: String) -> String {
    if earlier.is_empty() || now.starts_with(earlier) {
        return now;
    }
    if now.is_empty() {
        return earlier.to_owned();
    }
    format!("{earlier}\n{now}")
}

pub fn picked(
    relevance: &LessonRelevance,
    lessons: &[&InjectableLesson],
    session: &str,
    query: &str,
    limit: usize,
) -> Vec<i64> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    relevance
        .select(
            lessons,
            Ask {
                session,
                query,
                limit,
                audience: SessionAudience::Operator,
                topic_only: None,
                program: false,
            },
        )
        .iter()
        .map(|lesson| lesson.id)
        .collect()
}
