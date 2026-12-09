use super::system_reminder::{Producer, inline_block};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyDemand {
    Required,
    None,
}

pub const STEERING_LEAD: &str = "Steering note from the operator's proxy:";

pub const REPLY_LINE: &str = "If it is already done or does not apply, say so in a line.";

pub fn build_steering_block(inner: &str) -> String {
    build_steering_block_with(inner, ReplyDemand::Required)
}

pub fn build_steering_block_with(inner: &str, reply: ReplyDemand) -> String {
    let body = match reply {
        ReplyDemand::Required => format!("{STEERING_LEAD}\n\n{inner}\n\n{REPLY_LINE}"),
        ReplyDemand::None => format!("{STEERING_LEAD}\n\n{inner}"),
    };
    inline_block(Producer::Steering, &body)
}
