use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplyOrigin {
    Sender,
    ReplyAction,
    Newest,
    Inferred,
    None,
}

impl ReplyOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sender => "sender",
            Self::ReplyAction => "reply_action",
            Self::Newest => "newest",
            Self::Inferred => "inferred",
            Self::None => "none",
        }
    }

    pub fn is_stated(self) -> bool {
        matches!(self, Self::Sender | Self::ReplyAction)
    }
}
