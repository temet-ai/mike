use uuid::Uuid;

use super::{
    CLIENT_ROUTE, ForPromptRequest, Prepared, deadline::empty, delivers, let_through_share,
    refresh_current_context, timing::Trace,
};
use crate::lesson_cache::assignment::{Assignment, assign};
use crate::lesson_cache::scores::remember_choice;
use crate::lesson_cache::situation::Placed;
use crate::lesson_cache::{Choice, SessionAudience, StepAsk};
use crate::lesson_delivery::candidates::{CandidateAsk, ClientHeld, LeaveOut, Offers, candidates};
use crate::lesson_delivery::prompt_context::PromptContext;
use crate::lesson_delivery::step::{Step, is_advice};
use crate::lesson_delivery::supply_tally::{
    Outcome, SupplyReason, SupplyTally, spawn_record_supply,
};
use crate::lesson_delivery::worked_example::Now;
use crate::lesson_delivery::{DeliveredLesson, audience, copied_history};
use crate::lesson_worker::LessonSnapshot;
use crate::lesson_worker::relevance::embed_words;
use crate::llm::decisions::point::Decider;
use crate::reminders::supply_floor;
use crate::reminders::supply_floor::let_through::Share;
use crate::reminders::supply_floor::step::{AtStep, StepAnswers, ask_at_step};
use crate::state::AppState;

pub(super) const ROUTE: &str = "step";
const ASKED_ABOUT: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Given {
    lesson_id: i64,
    score: f32,
    choice: Choice,
    assignment: Option<Assignment>,
}

pub(super) fn commit(state: &AppState, session: &str, given: &[Given], outcome: Outcome) {
    for one in given {
        remember_choice(session, one.lesson_id, (one.score, one.choice));
    }
    let assigned: Vec<(i64, Assignment)> = given
        .iter()
        .filter_map(|one| Some((one.lesson_id, one.assignment?)))
        .collect();
    assign(session, &assigned);
    spawn_record_supply(state, session, ROUTE, outcome);
}

fn nothing(reason: SupplyReason) -> Prepared {
    prepared(Vec::new(), Vec::new(), Outcome::early(reason))
}

fn prepared(lessons: Vec<DeliveredLesson>, given: Vec<Given>, outcome: Outcome) -> Prepared {
    let mut response = empty();
    response.arm = CLIENT_ROUTE;
    response.lessons = lessons;
    Prepared {
        response,
        outcome,
        card: None,
        primed: true,
        at_step: Some(given),
    }
}

pub(super) async fn prepare(
    state: &AppState,
    session: Uuid,
    request: &mut ForPromptRequest,
    (step, last_call): (&Step, Option<&str>),
    trace: &mut Trace<'_>,
) -> Prepared {
    trace.at_step();
    if !delivers(state) {
        return nothing(SupplyReason::Off);
    }
    let Some(decider) = state.decider(supply_floor::POINT).map(Decider::inline) else {
        return nothing(SupplyReason::Off);
    };
    trace.phase("context");
    let cwd = request.cwd.as_deref().unwrap_or(&request.project);
    let lookup = copied_history::look_up(state, session);
    let ((primed, place), (), audience, ()) = tokio::join!(
        crate::extract::signals::prime_request(state, &request.session),
        refresh_current_context(state, session),
        audience::of_session(state.persist(), &request.session, Some(cwd)),
        copied_history::wait_for(lookup),
    );
    request.project_id = place.map(|place| place.project_id);
    let request: &ForPromptRequest = request;
    if !primed.known() {
        return nothing(SupplyReason::StateUnknown);
    }
    let snapshot = state.lesson_cache.load_full();
    let words = step.words();
    trace.phase("retrieval");
    if !embed_words(&snapshot.relevance, &state.embedding_service, &words).await {
        return nothing(SupplyReason::NoAnswer);
    }
    trace.phase("selection");
    let found = near(state, &snapshot, request, (&words, &audience)).await;
    let share = last_call.map_or_else(Share::default, |_| {
        let_through_share(state, &request.session, &audience)
    });
    answered((state, &decider), (session, request), (step, share), found).await
}

struct Found<'a> {
    near: Vec<Placed<'a>>,
    tally: SupplyTally,
}

async fn near<'a>(
    state: &AppState,
    snapshot: &'a LessonSnapshot,
    request: &'a ForPromptRequest,
    (words, audience): (&'a str, &'a SessionAudience),
) -> Found<'a> {
    let session = request.session.as_str();
    let ask = CandidateAsk {
        snapshot,
        session_id: session,
        project_id: request.project_id,
        placed_versions: request.placed_versions.as_ref(),
        client: ClientHeld {
            ids: &request.held,
            versions: request.held_versions.as_ref(),
            tags: &[],
        },
        leave_out: if state.in_force.toggles().recall_injector {
            LeaveOut::Withheld
        } else {
            LeaveOut::Nothing
        },
        jev_earlier: false,
        query: words,
        now: Now {
            prompt: &request.prompt,
            ..Now::default()
        },
    };
    let Offers {
        mut lessons,
        example: only_beside_a_prompt,
        mut tally,
    } = candidates(&ask);
    let all = lessons.len() + usize::from(only_beside_a_prompt.is_some());
    lessons.retain(|lesson| is_advice(lesson));
    let ask = StepAsk {
        session,
        words,
        audience,
        limit: ASKED_ABOUT,
    };
    let found = snapshot
        .relevance
        .near_step(&lessons, &ask, &snapshot.repeats)
        .await;
    tally.near_a_step(all - lessons.len(), &found);
    Found {
        near: found.near,
        tally,
    }
}

async fn answered(
    (state, decider): (&AppState, &Decider),
    (session, request): (Uuid, &ForPromptRequest),
    (step, let_through): (&Step, Share),
    Found { near, mut tally }: Found<'_>,
) -> Prepared {
    let answers = if near.is_empty() {
        StepAnswers::default()
    } else {
        let earlier = PromptContext::before_a_step(&state.store, state.persist(), session).await;
        let at = AtStep {
            session: &request.session,
            prompt: &request.prompt,
            earlier: &earlier,
            step,
            let_through,
        };
        ask_at_step(decider, &at, &near).await
    };
    tally.answered_at_a_step(answers.kept.len(), answers.held, answers.no_answer);
    let mut lessons: Vec<DeliveredLesson> = near
        .iter()
        .filter(|placed| answers.kept.iter().any(|(id, _)| *id == placed.lesson.id))
        .map(|placed| DeliveredLesson::of(placed.lesson))
        .collect();
    let held = copied_history::leave_out_held(&request.session, &mut lessons);
    tally.held_since(held);
    crate::model_need::filter(
        &state.lesson_cache.load(),
        (&request.session, request.project_id, &request.prompt),
        Some(decider),
        &mut tally,
        &mut lessons,
        |lesson| {
            let (_, assignment) = answers.kept.iter().find(|(id, _)| *id == lesson.id)?;
            ((*assignment)?.chance >= 1.0).then(|| lesson.into())
        },
    )
    .await;
    let given = near
        .iter()
        .filter(|placed| lessons.iter().any(|sent| sent.id == placed.lesson.id))
        .filter_map(|placed| {
            let (_, assignment) = answers
                .kept
                .iter()
                .find(|(id, _)| *id == placed.lesson.id)?;
            Some(Given {
                lesson_id: placed.lesson.id,
                score: placed.relevance,
                choice: placed.choice,
                assignment: assignment.filter(|_| {
                    !tally
                        .model_assignments
                        .iter()
                        .any(|(id, _)| *id == placed.lesson.id)
                }),
            })
        })
        .collect();
    let outcome = Outcome {
        tally,
        ..Outcome::default()
    };
    prepared(lessons, given, outcome)
}

#[cfg(test)]
#[path = "at_step_tests.rs"]
mod tests;
