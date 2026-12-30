pub mod examples;
pub mod numbers;

#[cfg(test)]
mod examples_db_tests;

pub use examples::sync_lesson_step_examples;

pub const AXIS: &str = "step_*";
pub const SITUATION_AXIS: &str = "situation_*";
pub const ABOUT_AXIS: &str = "lesson_*";
