use crate::lesson_cache::scores::remember_chosen;
use crate::lesson_cache::{Choice, Considered, Draw, DrawShares, DrawStage, LeftAt};
use crate::lesson_worker::InjectableLesson;
use crate::reminders::supply_floor::decided::context_of;
use crate::reminders::supply_floor::let_through::draw;

const LONGEST: usize = 1_500;
const COMES_UP_AT: f64 = 0.5;

#[derive(Debug, Clone, Copy)]
pub struct Enrolled<'a> {
    pub lesson: &'a InjectableLesson,
    pub draw: Draw,
}

fn stage_and_share(left_at: LeftAt, program: bool, shares: DrawShares) -> Option<(DrawStage, f64)> {
    match left_at {
        LeftAt::Unlikely if program => Some((DrawStage::Learned, shares.held_from_a_program)),
        LeftAt::Unlikely => Some((DrawStage::Learned, shares.held_from_a_person)),
        LeftAt::SituationHeld | LeftAt::BelowFloor => {
            Some((DrawStage::Match, shares.below_the_match))
        }
        LeftAt::Chosen | LeftAt::OverBudget => None,
    }
}

fn may_go_out(one: &Considered<'_>) -> bool {
    let choice = one.placed.choice;
    let program = choice.inputs.is_some_and(|inputs| inputs.program);
    let came_up = choice
        .selection
        .is_some_and(|selection| selection.applicable >= COMES_UP_AT);
    let lesson = one.placed.lesson;
    lesson.text.len() <= LONGEST && (program || !lesson.situational || came_up)
}

fn drawn_or_control(stage: DrawStage, share: f64, dice: f64) -> Option<Draw> {
    let enrolled = match stage {
        DrawStage::Match => dice < 2.0 * share,
        DrawStage::Learned | DrawStage::Model | DrawStage::Step => share > 0.0,
    };
    enrolled.then_some(Draw {
        stage,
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
        .filter(|one| may_go_out(one))
        .filter_map(|one| {
            let inputs = one.placed.choice.inputs?;
            let (stage, share) = stage_and_share(one.left_at, inputs.program, shares)?;
            Some((*one, stage, share))
        })
        .take(room)
        .filter_map(|(one, stage, share)| {
            let dice = draw(session, context, one.placed.lesson.id);
            Some((one, drawn_or_control(stage, share, dice)?))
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
