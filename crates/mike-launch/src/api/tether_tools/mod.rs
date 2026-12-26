mod part;

use std::time::Duration;

use axum::Json;
use axum::extract::{Path, Query};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use part::part;

const MAX_WAIT_MS: u64 = 5_000;

#[derive(Debug, Deserialize)]
pub struct WaitQuery {
    #[serde(default)]
    wait_ms: u64,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ClientTools {
    pub groups: Vec<&'static str>,
}

pub async fn get_client_tools(
    Path(id): Path<String>,
    Query(query): Query<WaitQuery>,
) -> Result<Json<ClientTools>, StatusCode> {
    let session = Uuid::parse_str(&id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let at_most = Duration::from_millis(query.wait_ms.min(MAX_WAIT_MS));
    let groups = crate::client_tools::wait_for(&session.to_string(), at_most).await;
    Ok(Json(ClientTools { groups }))
}

#[cfg(test)]
mod tests;
