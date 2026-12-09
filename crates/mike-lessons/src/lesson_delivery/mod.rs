pub mod attribution;
#[cfg(test)]
mod earlier_tests;
pub mod held;
pub mod holdings;
pub mod hooks;
pub mod origin;
pub mod prompt_context;
pub mod select;
pub mod supplied;

pub use supplied::remember_scores;

pub use held::{HeldTag, REVISION_MARK, held_lesson_ids, held_lesson_tags, is_held};
pub use origin::label_mod_lessons;
pub use select::catalog_for_prompt;
pub use select::{
    DeliveredLesson, PromptLessons, already_present_ids, client_held, revisions_of,
    select_for_prompt, tagged_in_body,
};

pub const LESSON_TAG_OPEN: &str = "[lesson:";
pub const LESSONS_HEADING: &str = "Lessons recorded from earlier sessions in this project:";
pub const CLIENT_ROUTE: &str = "mod";

pub fn client_holds_lessons(
    toggle_on: bool,
    snapshot: &crate::lesson_worker::LessonSnapshot,
    session_id: &str,
) -> bool {
    toggle_on && snapshot.relevance.holdings().is_client(session_id)
}

#[cfg(test)]
pub mod origin_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod topic_holdings_tests;
