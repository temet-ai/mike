pub mod replies;
pub mod reply;

use std::sync::Arc;

use serde::Deserialize;
use serde_json::value::RawValue;

pub type Message = Arc<RawValue>;

pub use reply::{ContinuedReply, NO_REPLY};

pub fn role_of(message: &RawValue) -> Option<&str> {
    #[derive(Deserialize)]
    struct Role<'a> {
        #[serde(borrow, default)]
        role: Option<&'a str>,
    }
    serde_json::from_str::<Role<'_>>(message.get())
        .ok()
        .and_then(|r| r.role)
}
