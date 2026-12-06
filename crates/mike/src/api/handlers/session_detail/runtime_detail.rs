use crate::store::persistence::runtime_repo::RuntimePersist as _;
use axum::http::StatusCode;
use serde::Serialize;
use uuid::Uuid;

use super::SessionDetail;
use crate::store::persistence::runtime::SessionObservationRow;
use crate::store::persistence::{PersistError, PersistHandle};

#[cfg(test)]
#[path = "runtime_detail_tests.rs"]
mod runtime_detail_tests;

const WIRE_ONLY_RUNTIME: &str = "claude";

#[derive(Serialize)]
pub(crate) struct ItemPage {
    items: Vec<crate::store::persistence::runtime::RuntimeItemRow>,
    offset: usize,
    limit: usize,
    has_more: bool,
}

fn unavailable(error: PersistError) -> StatusCode {
    tracing::warn!(error = %error, "session runtime observation read failed");
    StatusCode::INTERNAL_SERVER_ERROR
}

fn runtime_rows_possible(observation: Option<&SessionObservationRow>) -> bool {
    observation.is_some_and(|row| row.runtime != WIRE_ONLY_RUNTIME)
}

pub(super) async fn attach(
    handle: &PersistHandle,
    id: &str,
    detail: &mut SessionDetail,
    offset: usize,
    limit: usize,
) -> Result<(), StatusCode> {
    let session = Uuid::parse_str(id).map_err(|_| StatusCode::NOT_FOUND)?;
    let limit = limit.clamp(1, 100);
    detail.observation = handle
        .runtime()
        .session_observations(&[session])
        .await
        .map_err(unavailable)?
        .into_iter()
        .next();
    let mut items = Vec::new();
    if runtime_rows_possible(detail.observation.as_ref()) {
        let (listed, captures) = tokio::join!(
            handle.runtime().list_runtime_items(
                session,
                limit as i64 + 1,
                i64::try_from(offset).unwrap_or(i64::MAX)
            ),
            handle.runtime().list_capture_exchanges(session, 1, 0),
        );
        detail.captures_available = !captures.map_err(unavailable)?.is_empty();
        items = listed.map_err(unavailable)?;
    }
    let has_more = items.len() > limit;
    if has_more {
        items.pop();
    }
    detail.runtime_items = Some(ItemPage {
        items,
        offset,
        limit,
        has_more,
    });
    if let Some(observation) = &detail.observation {
        detail.summary.busy |= observation.lifecycle.as_deref() == Some("active");
    }
    Ok(())
}
