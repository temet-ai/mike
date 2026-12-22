pub mod composition;
pub mod genuine;
pub mod machine_text;
pub mod mail_text;
pub mod manifest;
pub mod prompt_blocks;
pub mod prompt_classify;
pub mod read_dedup;
pub mod splice;
mod splice_align;
mod splice_fence;
mod splice_raw;
#[cfg(any(test, feature = "test-seams"))]
mod splice_test_support;
pub mod sse_message;
pub mod steering_block;
pub mod system_reminder;
pub mod text_span;
pub mod volatile;
