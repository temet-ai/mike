use std::collections::{BTreeMap, HashSet};

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::decision_labels::LabelSettings;
use crate::lesson_cache::SessionAudience;
use crate::lesson_cache::supply_hold::{self, AskedBy, LessonNews};
use crate::lesson_delivery::audience;
use crate::lesson_delivery::copied_history;
use crate::lesson_delivery::holdings::{spawn_record_call, spawn_record_holdings};
use crate::lesson_delivery::prompt_context::PromptContext;
use crate::lesson_delivery::supply_tally::{Outcome, SupplyReason, spawn_record_supply};
use crate::lesson_delivery::{
    self, CLIENT_ROUTE, DeliveredLesson, MOST_TOPICS, PromptLessons, PromptTopics, TopicLine,
};
use crate::lesson_worker::LessonSnapshot;
use crate::lesson_worker::relevance::{PromptNow, earlier_turns, embed_now};
use crate::memory_keeper::block::Block;
use crate::memory_keeper::deliver::{CardAsk, card_for, serves_cards};
use crate::memory_keeper::supply::Carrier;
use crate::parts::PartSettings as _;
use crate::recall_injector::{formatter, topic_line};
use crate::reminders::supply_floor::let_through::Share;
use crate::reminders::supply_floor::rows::{ForPrompt, keep_for_prompt};
use crate::reminders::supply_floor::{self, Candidate, Context};
use crate::state::AppState;
use crate::state::lesson_hooks::PromptAsk;
use crate::state_store;
use mike_base::session_state::{ContextRow, current};

#[derive(Debug, Deserialize)]
pub struct ForPromptRequest {
    session: String,
    project: String,
    prompt: String,
    #[serde(default)]
    held: Vec<i64>,
    #[serde(default)]
    held_versions: Option<std::collections::HashMap<i64, String>>,
    #[serde(default, rename = "refresh")]
    _refresh: bool,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default = "wants_card")]
    card: bool,
    #[serde(skip)]
    project_id: Option<i64>,
}

fn wants_card() -> bool {
    true
}

impl ForPromptRequest {
    pub(crate) fn of_proxied_session(ask: &PromptAsk<'_>) -> Self {
        Self {
            session: ask.session.to_string(),
            project: ask.cwd.to_owned(),
            prompt: ask.prompt.to_owned(),
            held: ask.held.clone(),
            held_versions: None,
            _refresh: false,
            cwd: Some(ask.cwd.to_owned()),
            card: true,
            project_id: None,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ForPromptResponse {
    arm: &'static str,
    pub(crate) lessons: Vec<DeliveredLesson>,
    pub(crate) topic_catalog: Option<String>,
    memory_grammar: Option<&'static str>,
    pub(crate) memory_topics: Vec<String>,
    pub(crate) memory_keeper: Option<String>,
    pub(crate) memory_keeper_hash: Option<String>,
}

struct Lessons {
    arm: &'static str,
    lessons: Vec<DeliveredLesson>,
    memory_topics: Option<Vec<TopicLine>>,
    outcome: Outcome,
}

pub async fn post_for_prompt(
    State(state): State<AppState>,
    Json(request): Json<ForPromptRequest>,
) -> Result<Json<ForPromptResponse>, StatusCode> {
    let Ok(session) = Uuid::parse_str(&request.session) else {
        return Err(StatusCode::BAD_REQUEST);
    };
    Ok(Json(for_prompt(&state, session, request).await))
}

pub(crate) async fn for_prompt(
    state: &AppState,
    session: Uuid,
    mut request: ForPromptRequest,
) -> ForPromptResponse {
    let cwd = request.cwd.as_deref().unwrap_or(&request.project);
    let lookup = delivers(state)
        .then(|| copied_history::look_up(state, session))
        .flatten();
    let (context, earlier, (primed, place), (), audience, ()) = tokio::join!(
        PromptContext::load(state.persist(), session),
        earlier_turns(state.persist(), &state.embedding_service, session),
        crate::extract::signals::prime_request(state, &request.session),
        refresh_current_context(state, session),
        audience::of_session(state.persist(), &request.session, Some(cwd)),
        copied_history::wait_for(lookup),
    );
    request.project_id = place.map(|place| place.project_id);
    supply_hold::asked(&request.session, AskedBy::ForPrompt, &request.prompt);
    let lessons = if primed.known() {
        let query = match_text(state, &context, &request, earlier.as_deref()).await;
        chosen(state, &request, (&query, context), audience).await
    } else {
        withheld(&request.session)
    };
    spawn_record_supply(
        state,
        &request.session,
        CLIENT_ROUTE,
        lessons.outcome.clone(),
    );
    if primed.known() && lessons.arm == CLIENT_ROUTE {
        let snapshot = state.lesson_cache.load();
        let confirms = request.held_versions.is_some();
        record_given(
            state,
            &snapshot,
            (&request.session, confirms),
            &lessons.lessons,
        );
    }
    let card = if request.card {
        card(state, session, &request).await
    } else {
        None
    };
    let topics = lessons.memory_topics.map(|lines| {
        let entries: BTreeMap<_, _> = lines.into_iter().map(|l| (l.topic, l.entry)).collect();
        entries.into_values().collect::<Vec<_>>()
    });
    ForPromptResponse {
        arm: lessons.arm,
        lessons: lessons.lessons,
        topic_catalog: topics
            .as_deref()
            .and_then(|entries| formatter::memory_note(&topic_line::names_of(entries), true)),
        memory_grammar: topics.is_some().then_some(formatter::MEMORY_TAG_GRAMMAR),
        memory_topics: topics.unwrap_or_default(),
        memory_keeper_hash: card.as_ref().map(|block| block.hash.clone()),
        memory_keeper: card.map(|block| block.text),
    }
}

fn delivers(state: &AppState) -> bool {
    let settings = state.in_force.settings();
    let reminders = settings
        .features
        .get::<crate::features_settings::RemindersOverlay>();
    state.in_force.toggles().mod_lesson_delivery && reminders.inject_lessons
}

async fn chosen(
    state: &AppState,
    request: &ForPromptRequest,
    (query, context): (&str, PromptContext),
    audience: SessionAudience,
) -> Lessons {
    let share = let_through_share(state, &request.session, &audience);
    let mut lessons = lessons(state, request, query, audience);
    if lessons.outcome.early.is_some() {
        return lessons;
    }
    let asked = lessons.lessons.len();
    let topics = lessons.memory_topics.take();
    let named = topics.is_some();
    let offered = Offered::all(lessons.lessons, topics.unwrap_or_default());
    let (kept, topics) =
        Offered::sorted(above_floor(state, request, (context, share), offered).await);
    lessons.memory_topics = named.then_some(topics);
    let snapshot = state.lesson_cache.load();
    let sent: HashSet<i64> = kept.rows.iter().map(|lesson| lesson.id).collect();
    lessons.outcome.tally.jev_kept(asked, &kept);
    lessons.lessons = kept.rows;
    lessons
        .lessons
        .retain(|lesson| !snapshot.repeats_one_of(lesson.id, &sent));
    let repeated = sent.len() - lessons.lessons.len();
    let held = copied_history::leave_out_held(&request.session, &mut lessons.lessons);
    lessons.outcome.tally.held_since(held + repeated);
    lessons
}

fn withheld(session: &str) -> Lessons {
    tracing::info!(
        session_id = %session,
        outcome = "lessons_state_unknown",
        "lessons withheld for this prompt: the session's state did not load in time"
    );
    Lessons {
        arm: CLIENT_ROUTE,
        lessons: Vec::new(),
        memory_topics: None,
        outcome: Outcome::early(SupplyReason::StateUnknown),
    }
}

async fn match_text(
    state: &AppState,
    context: &PromptContext,
    request: &ForPromptRequest,
    earlier: Option<&[Vec<f32>]>,
) -> String {
    let query = context.query(&request.prompt);
    let snapshot = state.lesson_cache.load_full();
    let now = PromptNow {
        session: &request.session,
        query: &query,
        prompt: &request.prompt,
        earlier,
    };
    if embed_now(&snapshot.relevance, &state.embedding_service, now).await {
        query
    } else {
        request.prompt.clone()
    }
}

async fn above_floor(
    state: &AppState,
    request: &ForPromptRequest,
    (earlier, let_through): (PromptContext, Share),
    chosen: Vec<Offered>,
) -> ForPrompt<Offered> {
    let decider = state
        .decider(supply_floor::POINT)
        .map(crate::llm::decisions::point::Decider::inline);
    let context = Context {
        session: request.session.as_str(),
        request_id: 0,
        text: &request.prompt,
        earlier,
        let_through,
        ..Context::default()
    };
    keep_for_prompt(decider.as_ref(), context, chosen, Offered::candidate).await
}

fn let_through_share(state: &AppState, session: &str, audience: &SessionAudience) -> Share {
    let settings = LabelSettings::in_force(&state.in_force);
    if audience::run_by_a_program(session, audience) {
        Share::percent(settings.let_through_percent_programs).in_any_situation()
    } else {
        Share::percent(settings.let_through_percent)
    }
}

enum Offered {
    Lesson(DeliveredLesson),
    Topic(TopicLine),
}

impl Offered {
    fn all(lessons: Vec<DeliveredLesson>, topics: Vec<TopicLine>) -> Vec<Self> {
        let lessons = lessons.into_iter().map(Self::Lesson);
        lessons.chain(topics.into_iter().map(Self::Topic)).collect()
    }

    fn sorted(kept: ForPrompt<Self>) -> (ForPrompt<DeliveredLesson>, Vec<TopicLine>) {
        let (mut rows, mut topics) = (Vec::new(), Vec::new());
        for offered in kept.rows {
            match offered {
                Self::Lesson(lesson) => rows.push(lesson),
                Self::Topic(topic) => topics.push(topic),
            }
        }
        let lessons = ForPrompt {
            rows,
            not_yet: kept.not_yet,
            no_answer: kept.no_answer,
        };
        (lessons, topics)
    }

    fn candidate(&self) -> Candidate<'_> {
        match self {
            Self::Lesson(lesson) => Candidate {
                id: lesson.id,
                kind: &lesson.kind,
                text: &lesson.text,
                situational: lesson.situational,
                topic_line: false,
            },
            Self::Topic(topic) => Candidate {
                id: topic.lesson_id,
                kind: &topic.kind,
                text: &topic.text,
                situational: topic.situational,
                topic_line: true,
            },
        }
    }
}

async fn card(state: &AppState, session: Uuid, request: &ForPromptRequest) -> Option<Block> {
    if !serves_cards(state) {
        return None;
    }
    card_for(
        state,
        &CardAsk {
            session,
            project_id: request.project_id,
            prompt: Some(&request.prompt),
            cwd: request.cwd.as_deref(),
            carrier: Carrier::Mod,
        },
    )
    .await
}

fn lessons(
    state: &AppState,
    request: &ForPromptRequest,
    query: &str,
    audience: SessionAudience,
) -> Lessons {
    let toggles = state.in_force.toggles();
    let settings = state
        .in_force
        .settings()
        .features
        .get::<crate::features_settings::RemindersOverlay>();
    if !delivers(state) {
        return Lessons {
            arm: "off",
            lessons: Vec::new(),
            memory_topics: None,
            outcome: Outcome::early(SupplyReason::Off),
        };
    }
    let snapshot = state.lesson_cache.load();
    let session = request.session.as_str();
    crate::client_stages::declare_from_client(state, session, [crate::client_stages::LESSONS]);
    track_client_holdings(state, &snapshot, request);
    let selection = lesson_delivery::select_counted(PromptLessons {
        snapshot: &snapshot,
        session_id: session,
        project_id: request.project_id,
        prompt: query,
        held: &request.held,
        held_versions: request.held_versions.as_ref(),
        held_tags: &[],
        limit: settings.max_lessons_to_inject,
        content_only: toggles.recall_injector,
        audience: audience.clone(),
    });
    let room = settings
        .max_lessons_to_inject
        .saturating_sub(selection.lessons.len());
    let memory_topics = toggles.recall_injector.then(|| {
        let mut topics = lesson_delivery::topics_for_prompt(PromptTopics {
            snapshot: &snapshot,
            session,
            project_id: request.project_id,
            prompt: &request.prompt,
            limit: room.min(MOST_TOPICS),
            audience,
        });
        topics.retain(|topic| {
            !selection
                .lessons
                .iter()
                .any(|lesson| snapshot.state_the_same_rule(lesson.id, topic.lesson_id))
        });
        topics
    });
    Lessons {
        arm: CLIENT_ROUTE,
        lessons: selection.lessons,
        memory_topics,
        outcome: Outcome {
            tally: selection.tally,
            early: None,
        },
    }
}

async fn refresh_current_context(state: &AppState, session: Uuid) {
    let Some(persist) = state.persist() else {
        return;
    };
    match read_current_context(persist, session).await {
        Ok(Some(row)) => current::remember(&session.to_string(), row),
        Ok(None) => {}
        Err(problem) => {
            tracing::warn!(session_id = %session, %problem, "lesson delivery: the current context was not read; holdings keep their last answer");
        }
    }
}

async fn read_current_context(
    persist: &crate::store::persistence::PersistHandle,
    session: Uuid,
) -> Result<Option<ContextRow>, String> {
    let budget = state_store::REQUEST_PRIME_BUDGET;
    match tokio::time::timeout(budget, persist.current_context_of(session)).await {
        Ok(read) => read.map_err(|error| error.to_string()),
        Err(_) => Err(format!("ran past its {} ms budget", budget.as_millis())),
    }
}

fn track_client_holdings(state: &AppState, snapshot: &LessonSnapshot, request: &ForPromptRequest) {
    let session = request.session.as_str();
    let Some(versions) = request.held_versions.as_ref() else {
        let listed = lesson_delivery::revisions_of(snapshot, request.project_id, &request.held);
        supply_hold::note_lessons(session, &listed, LessonNews::Seen);
        return;
    };
    let held = lesson_delivery::client_held(snapshot, request.project_id, versions);
    supply_hold::note_lessons(session, &held, LessonNews::Seen);
    let fresh = snapshot.relevance.holdings().hold(session, &held);
    spawn_record_holdings(state, session, CLIENT_ROUTE, fresh, None);
}

fn record_given(
    state: &AppState,
    snapshot: &LessonSnapshot,
    (session, client_confirms): (&str, bool),
    lessons: &[DeliveredLesson],
) {
    let given: Vec<(i64, i32)> = lessons
        .iter()
        .map(|lesson| (lesson.id, lesson.rev))
        .collect();
    let news = if client_confirms {
        LessonNews::Offered
    } else {
        LessonNews::Supplied(None)
    };
    supply_hold::note_lessons(session, &given, news);
    if !client_confirms {
        let fresh = snapshot.relevance.holdings().hold(session, &given);
        spawn_record_holdings(state, session, CLIENT_ROUTE, fresh, None);
    }
    let bytes: usize = lessons.iter().map(|lesson| lesson.text.len()).sum();
    spawn_record_call(
        state,
        session,
        i32::try_from(lessons.len()).unwrap_or(i32::MAX),
        i64::try_from(bytes).unwrap_or(i64::MAX),
    );
}

#[cfg(test)]
#[path = "lesson_delivery_for_prompt_unprimed.rs"]
mod for_prompt_unprimed;

#[cfg(test)]
#[path = "lesson_delivery_holdings_tests.rs"]
mod holdings_tests;

#[cfg(test)]
#[path = "lesson_delivery_supply_calls_tests.rs"]
mod supply_calls_tests;

#[cfg(test)]
#[path = "lesson_delivery_audience_tests.rs"]
mod audience_tests;

#[cfg(test)]
#[path = "lesson_delivery_situation_tests.rs"]
mod situation_tests;

#[cfg(test)]
#[path = "lesson_delivery_topics_tests.rs"]
mod topics_tests;

#[cfg(test)]
#[path = "lesson_delivery_opening_tests.rs"]
mod opening_tests;

#[cfg(test)]
#[path = "../lesson_delivery/copied_history_tests.rs"]
mod copied_history_tests;
