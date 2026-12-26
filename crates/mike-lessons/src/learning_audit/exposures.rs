use serde_json::{Value, json};

use super::fetch::Window;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::eval_repo::EvalPersist as _;

mod comparisons;
mod read;
mod section;

pub(super) async fn recorded(handle: &PersistHandle, window: &Window) -> anyhow::Result<Value> {
    let lessons = handle
        .eval()
        .list_lesson_exposures(None, window.start, window.end)
        .await?;
    let comparisons = read::comparisons(handle.pool(), window).await?;
    Ok(json!({
        "from": window.start,
        "until": window.end,
        "lessons": lessons,
        "measure": "recorded_exposure_association",
        "comparisons": comparisons,
    }))
}

pub(super) fn render(exposures: &Value) -> Vec<String> {
    exposures
        .get("comparisons")
        .map(section::section)
        .unwrap_or_default()
}
