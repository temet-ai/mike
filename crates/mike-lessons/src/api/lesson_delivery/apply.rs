use super::{ForPromptRequest, ForPromptResponse, Prepared, at_step};
use crate::lesson_cache::supply_hold::{self, LessonNews};
use crate::lesson_delivery::holdings::{spawn_record_call, spawn_record_holdings};
use crate::lesson_delivery::supply_tally::spawn_record_supply;
use crate::lesson_delivery::{CLIENT_ROUTE, DeliveredLesson};
use crate::lesson_worker::LessonSnapshot;
use crate::memory_keeper::deliver::commit_card;
use crate::state::AppState;

impl Prepared {
    pub(super) fn commit(
        self,
        state: &AppState,
        request: &ForPromptRequest,
        confirms: bool,
    ) -> ForPromptResponse {
        let session = request.session.as_str();
        if let Some(given) = self.at_step {
            at_step::commit(state, session, &given, self.outcome);
            return self.response;
        }
        spawn_record_supply(state, session, CLIENT_ROUTE, self.outcome);
        if self.primed && self.response.arm == CLIENT_ROUTE {
            spawn_record_call(state, session);
            if !confirms {
                record_given(
                    state,
                    &state.lesson_cache.load(),
                    session,
                    request.held_versions.is_some(),
                    &self.response.lessons,
                );
            }
        }
        if let Some(card) = self.card {
            commit_card(state, session, card);
        }
        self.response
    }
}

fn record_given(
    state: &AppState,
    snapshot: &LessonSnapshot,
    session: &str,
    client_confirms: bool,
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
}
