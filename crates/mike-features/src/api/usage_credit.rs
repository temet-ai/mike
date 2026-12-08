use super::usage::OpenRouterUsageResponse;
use crate::mike_state::credit::{self, Credit};

pub(super) fn observe_balance(api_key: &str, response: &OpenRouterUsageResponse) {
    let funded = response
        .credits_remaining
        .is_some_and(|balance| balance > 0.0);
    let key_open = response.limit_remaining.is_none_or(|left| left > 0.0);
    if funded && key_open {
        credit::observe(&credit::credit_scope(api_key), Credit::Answering);
    }
}
