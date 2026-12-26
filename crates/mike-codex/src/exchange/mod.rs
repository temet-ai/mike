mod answer;
mod input;

pub use answer::{Answer, AnswerBlock, read_answer};
pub use input::{NewInput, ToolOutput, read_new_input};

#[cfg(test)]
mod tests;
