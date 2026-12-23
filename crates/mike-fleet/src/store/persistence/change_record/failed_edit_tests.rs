use uuid::Uuid;

use super::test_seed::{self, ToolUse};
use crate::store::persistence::file_writes::{FileWriteFilter, fetch_writes_for_paths};

#[tokio::test]
async fn file_writes_of_an_edit_that_failed_do_not_prove_the_file_changed() -> anyhow::Result<()> {
    let Some(fx) = test_seed::fixture().await? else {
        return Ok(());
    };
    let pool = fx.handle.pool();
    let project = test_seed::project(pool).await?;
    let session = test_seed::session(pool, project, None).await?;
    let at = test_seed::micros_now()?;
    let request = test_seed::request(pool, session, project, at).await?;
    let path = format!("/work/{}.rs", Uuid::new_v4());
    let edit = ToolUse {
        session_id: session,
        request_id: request,
        name: "Edit",
        file_path: Some(&path),
        at,
    };
    let input = serde_json::json!({"file_path": path, "old_string": "a", "new_string": "a\nb"});
    let id = test_seed::tool_use_with_input(pool, &edit, &input).await?;
    sqlx::query("UPDATE tools.uses SET operation = 'write' WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    test_seed::failed_tool_result(pool, id, request, session, at).await?;
    let filter = FileWriteFilter {
        project_id: None,
        from: None,
        to: None,
        path: None,
        session_uuid: None,
        collisions_only: false,
    };
    let writes = fetch_writes_for_paths(pool, std::slice::from_ref(&path), &filter).await?;
    let delta: i32 = writes.iter().filter_map(|write| write.line_delta).sum();
    assert_eq!(delta, 0, "{writes:?}");
    fx.db.cleanup().await
}
