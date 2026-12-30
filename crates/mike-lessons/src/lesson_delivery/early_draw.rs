use crate::lesson_cache::scores::remember_chosen;
use crate::lesson_cache::{Choice, Considered, Draw, DrawShares, DrawStage, LeftAt};
use crate::lesson_worker::InjectableLesson;
use crate::reminders::supply_floor::decided::context_of;
use crate::reminders::supply_floor::let_through::draw;

const LONGEST: usize = 1_500;

#[derive(Debug, Clone, Copy)]
pub struct Enrolled<'a> {
    pub lesson: &'a InjectableLesson,
    pub draw: Draw,
}

fn may_go_out(one: &Considered<'_>) -> bool {
    let matched_too_weakly = matches!(one.left_at, LeftAt::SituationHeld | LeftAt::BelowFloor);
    let lesson = one.placed.lesson;
    let program = one
        .placed
        .choice
        .inputs
        .is_some_and(|inputs| inputs.program);
    matched_too_weakly && lesson.text.len() <= LONGEST && (program || !lesson.situational)
}

fn drawn_or_control(share: f64, dice: f64) -> Option<Draw> {
    (dice < 2.0 * share).then_some(Draw {
        stage: DrawStage::Match,
        chance: share,
        drawn: dice < share,
    })
}

pub fn enrol<'a>(
    (session, room): (&str, usize),
    shares: DrawShares,
    considered: &[Considered<'a>],
) -> Vec<Enrolled<'a>> {
    let context = context_of(session);
    let enrolled: Vec<(Considered<'a>, Draw)> = considered
        .iter()
        .filter(|one| one.placed.choice.inputs.is_some() && may_go_out(one))
        .take(room)
        .filter_map(|one| {
            let dice = draw(session, context, one.placed.lesson.id);
            Some((*one, drawn_or_control(shares.below_the_match, dice)?))
        })
        .collect();
    let going_out: Vec<_> = enrolled
        .iter()
        .filter(|(_, draw)| draw.drawn)
        .map(|(one, draw)| crate::lesson_cache::situation::Placed {
            choice: Choice {
                draw: Some(*draw),
                ..one.placed.choice
            },
            ..one.placed
        })
        .collect();
    remember_chosen(session, &going_out);
    enrolled
        .into_iter()
        .map(|(one, draw)| Enrolled {
            lesson: one.placed.lesson,
            draw,
        })
        .collect()
}

#[cfg(test)]
#[path = "early_draw_tests.rs"]
mod tests;
