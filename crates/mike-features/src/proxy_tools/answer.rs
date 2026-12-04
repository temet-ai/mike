use crate::state::AppState;

pub async fn answer_tool_call(state: &AppState, name: &str, project_path: &str) -> String {
    match name {
        crate::proxy_tools::roster::TOOL_NAME => {
            crate::proxy_tools::roster::answer(state, project_path).await
        }
        other => format!("mike has no tool named {other}, so it has nothing to answer with."),
    }
}
