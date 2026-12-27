pub mod attribution;
pub mod audience;
pub mod candidates;
pub mod considered;
pub mod copied_history;
#[cfg(test)]
mod earlier_tests;
pub mod early_draw;
pub mod held;
pub mod holdings;
pub mod hooks;
pub mod new_messages;
pub mod origin;
pub mod prompt_context;
pub mod proxied_prompt;
pub mod recipient;
#[cfg(test)]
mod repeats_tests;
mod said;
pub mod select;
#[cfg(test)]
mod shared_withheld_tests;
pub mod standing_file;
pub mod step;
pub mod supplied;
pub mod supply_tally;
pub mod worked_example;
#[cfg(test)]
mod worked_example_selection_tests;

pub use supplied::remember_scores;

#[cfg(any(test, feature = "test-seams"))]
pub use held::held_lesson_ids;
pub use held::{HeldTag, REVISION_MARK, held_lesson_tags, is_held};
pub use origin::label_mod_lessons;
pub use select::{
    DeliveredLesson, MOST_TOPICS, PromptLessons, PromptSelection, PromptTopics, TopicLine,
    already_present_ids, client_held, revisions_of, select_counted, tagged_in_body,
    topics_for_prompt,
};

pub const LESSON_TAG_OPEN: &str = "[lesson:";
pub const LESSONS_HEADING: &str = "Lessons recorded from earlier sessions in this project:";
pub const STANDING_HEADING: &str = "lessons mike learned for this project";
pub const CLIENT_ROUTE: &str = "mod";

pub fn client_holds_lessons(state: &crate::base_state::BaseState, session_id: &str) -> bool {
    crate::client_stages::left_to_client(state, session_id, crate::client_stages::LESSONS)
}

#[cfg(test)]
pub mod origin_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod topic_holdings_tests;
