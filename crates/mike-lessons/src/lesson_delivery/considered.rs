use crate::lesson_cache::{
    Considered, Draw, LeftAt, SelectionCall, SelectionEstimate, SelectionInputs,
};

#[derive(Debug, Clone, PartialEq)]
pub struct ConsideredRow {
    pub lesson_id: i64,
    pub revision: i32,
    pub situational: bool,
    pub left_at: LeftAt,
    pub score: f32,
    pub inputs: Option<SelectionInputs>,
    pub selection: Option<SelectionEstimate>,
    pub draw: Option<Draw>,
}

impl ConsideredRow {
    pub fn of(one: &Considered<'_>) -> Self {
        let lesson = one.placed.lesson;
        Self {
            lesson_id: lesson.id,
            revision: lesson.revision,
            situational: lesson.situational,
            left_at: one.left_at,
            score: one.placed.relevance,
            inputs: one.placed.choice.inputs,
            selection: one.placed.choice.selection,
            draw: None,
        }
    }

    pub fn is_kept_by_the_fit(&self) -> bool {
        self.left_at == LeftAt::Chosen
            && self
                .selection
                .is_some_and(|selection| selection.call == SelectionCall::Keep)
    }

    pub fn is_held_by_the_fit(&self) -> bool {
        self.left_at == LeftAt::Unlikely
    }

    pub fn is_drawn(&self) -> bool {
        self.draw.is_some_and(|draw| draw.drawn)
    }
}
