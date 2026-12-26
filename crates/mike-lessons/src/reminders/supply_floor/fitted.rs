use super::decided::{self, Decided, Remembered};
use super::{Answers, Candidate, Context, state};
use crate::lesson_cache::SelectionCall;
use crate::lesson_cache::scores::chosen_choice;

pub(super) fn goes_out(session: &str, lesson: &Candidate<'_>) -> bool {
    if lesson.topic_line {
        return false;
    }
    chosen_choice(session, lesson.id).is_some_and(|choice| {
        choice.draw.is_some_and(|draw| draw.drawn)
            || choice
                .selection
                .is_some_and(|selection| selection.call == SelectionCall::Keep)
    })
}

pub(super) fn kept(context: &Context<'_>, context_id: i64, lessons: &[Candidate<'_>]) -> Answers {
    let decisions = lessons.iter().map(|lesson| Remembered {
        lesson_id: lesson.id,
        decision: Decided::KeptByFit,
        asked: state::asked_about(context, lesson),
        assignment: None,
        near: None,
    });
    decided::remember(context.session, context_id, decisions);
    Answers {
        kept: lessons.iter().map(|lesson| lesson.id).collect(),
        ..Answers::default()
    }
}
