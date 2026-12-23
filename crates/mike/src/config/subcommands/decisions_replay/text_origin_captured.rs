use crate::llm::text_origin::Captured;
use crate::llm::text_origin::captured::{Arrival, captured_before};
use crate::store::persistence::PersistHandle;

pub(super) async fn captured(persist: &PersistHandle, arrival: &Arrival<'_>) -> Captured {
    let continued_reply = async {
        persist
            .predecessor_reply(arrival.request_id)
            .await
            .ok()
            .flatten()
    };
    captured_before(persist, arrival, continued_reply).await
}

#[cfg(test)]
#[path = "text_origin_captured_db_tests.rs"]
mod db_tests;
