use std::collections::{BTreeMap, HashMap};

use anyhow::Context as _;
use futures::stream::{self, StreamExt as _, TryStreamExt as _};
use mike_lessons::analysis::embeddings::EmbeddingService;
use mike_lessons::lesson_cache::marks::ChangeMark;
use mike_lessons::lesson_cache::relevance::{Ask, LessonRelevance, VectorsKey};
use mike_lessons::lesson_cache::{InjectableLesson, SessionAudience};
use mike_lessons::reminders::session_lessons_query::conversation_ask;
use mike_lessons::store::RequestStore;
use mike_lessons::store::models::{InterceptedRequest, RequestId};
use mike_lessons::store::persistence::PersistHandle;
use mike_lessons::store::persistence::reconstruct::ServedBody;
use mike_lessons::store::retention::RetentionPolicy;

use super::data::{Lesson, Turn, TurnRequest};
use super::steps::{StepTexts, step_texts};

const READS_AT_ONCE: usize = 8;
const TOP: usize = 3;
const QUERY_PROMPTS: usize = 3;
const MODEL: &str = "replay";
const EMBED_HELP: &str = "the embedding service gave no vector; --words-only leaves it out, \
--allow-remote lets one on another machine have the prompts and commands of the replayed turns";

pub struct Replay {
    pub persist: PersistHandle,
    pub embedder: Option<EmbeddingService>,
    pub lessons: Vec<Lesson>,
}

pub struct Asked {
    request_id: i64,
    is_tool_loop: bool,
    prompts: String,
    step: String,
    steps: String,
}

type Query = fn(&Asked) -> String;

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
    pub ranks: BTreeMap<(usize, usize), usize>,
    pub passed: BTreeMap<(usize, usize), usize>,
}

struct Loaded {
    request: TurnRequest,
    captured: Option<InterceptedRequest>,
    body: Option<ServedBody>,
}

async fn loaded(persist: &PersistHandle, request: TurnRequest) -> anyhow::Result<Loaded> {
    let id = u64::try_from(request.request_id)?;
    let (captured, body) = tokio::try_join!(
        persist.fetch_request_by_id(id),
        persist.fetch_request_body_by_id(id),
    )?;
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
            .filter(|lesson| lesson.reaches(turn) || Some(lesson.injectable.id) == covering)
            .collect()
    }

    async fn asked(&self, requests: &[TurnRequest], session: &str) -> anyhow::Result<Vec<Asked>> {
        let loaded: Vec<Loaded> = stream::iter(requests.to_vec())
            .map(|request| loaded(&self.persist, request))
            .buffered(READS_AT_ONCE)
            .try_collect()
            .await?;
        let mut store = RequestStore::new(RetentionPolicy::default());
        let mut asked = Vec::new();
        let mut steps = String::new();
        let mut newest_calls = Vec::new();
        for Loaded {
            request,
            captured,
            body,
        } in loaded
        {
            let Some(body) = body.filter(|_| request.in_turn) else {
                captured.map(|captured| store.insert(captured));
                continue;
            };
            let before = RequestId::from_raw(u64::try_from(request.request_id)?);
            let earlier = store.main_lane_prompts(session, before, QUERY_PROMPTS);
            let StepTexts {
                newest,
                since_prompt,
            } = step_texts(&body.bytes, &newest_calls);
            steps = continued(&steps, since_prompt);
            asked.push(Asked {
                request_id: request.request_id,
                is_tool_loop: request.is_tool_loop,
                prompts: conversation_ask(&body.bytes, &earlier).query,
                step: newest,
                steps: steps.clone(),
            });
            if let Some(captured) = captured {
                newest_calls.clone_from(&captured.tool_calls);
                store.insert(captured);
            }
        }
        Ok(asked)
    }

    pub async fn calls_answered(
        &self,
        turn: &Turn,
        requests: &[TurnRequest],
    ) -> anyhow::Result<Vec<(i64, String)>> {
        let asked = self.asked(requests, &turn.session).await?;
        let next = asked.iter().skip(1).map(|request| request.step.clone());
        Ok(asked
            .iter()
            .map(|request| request.request_id)
            .zip(next)
            .collect())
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
        let lessons: Vec<&InjectableLesson> =
            pool.iter().map(|lesson| &lesson.injectable).collect();
        let with_vectors = self.with_vectors(&pool).await;
        let words = LessonRelevance::default();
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
                    let chosen = picked(relevance, &lessons, &turn.session, &text);
                    seen.note((query, scoring), &chosen, covering, request.is_tool_loop);
                }
            }
        }
        Ok(seen)
    }
}

impl Seen {
    fn note(
        &mut self,
        at: (usize, usize),
        chosen: &[i64],
        covering: Option<i64>,
        is_tool_loop: bool,
    ) {
        if let Some(rank) = covering.and_then(|id| chosen.iter().position(|chosen| *chosen == id)) {
            let best = self.ranks.entry(at).or_insert(rank);
            *best = rank.min(*best);
        }
        if is_tool_loop && !chosen.is_empty() {
            *self.passed.entry(at).or_default() += 1;
        }
    }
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
                limit: TOP,
                audience: SessionAudience::Operator,
            },
        )
        .iter()
        .map(|lesson| lesson.id)
        .collect()
}
