use super::*;
use crate::store::persistence::project_state::ProjectState;

pub(crate) async fn dry_run_filter_rules(
    State(state): State<AppState>,
    Json(body): Json<FilterDryRunRequest>,
) -> Result<Json<FilterDryRunResponse>, Response> {
    let cfg = build_dry_run_ruleset(&state, body.rules).await?;
    let (raw, session_id) = load_dry_run_request(&state, body.request_id)
        .await
        .map_err(IntoResponse::into_response)?;
    let project = dry_run_project(&state, body.project.as_deref(), &session_id).await?;
    let project_id = project.as_ref().map(|p| p.id);

    let outcome = crate::filter::apply_request_filter(&raw, &cfg, project_id);
    let (changed, firing_rule_ids, filtered_bytes, original_len, filtered_len) = match outcome {
        crate::filter::FilterOutcome::Unchanged => {
            (false, Vec::new(), raw.clone(), raw.len(), raw.len())
        }
        crate::filter::FilterOutcome::Unspliceable { firing_rule_ids } => {
            (false, firing_rule_ids, raw.clone(), raw.len(), raw.len())
        }
        crate::filter::FilterOutcome::Rewrote {
            new_body,
            original_len,
            filtered_len,
            firing_rule_ids,
        } => (true, firing_rule_ids, new_body, original_len, filtered_len),
    };

    let (filtered_system, filtered_messages) =
        match serde_json::from_slice::<serde_json::Value>(&filtered_bytes) {
            Ok(mut v) => match v.as_object_mut() {
                Some(obj) => (obj.remove("system"), obj.remove("messages")),
                None => (None, None),
            },
            Err(_) => (None, None),
        };

    Ok(Json(FilterDryRunResponse {
        request_id: body.request_id,
        changed,
        project_id,
        project_uuid: project.as_ref().map(|p| p.project_uuid),
        project_path: project.map(|p| p.project_path).unwrap_or_default(),
        firing_rule_ids,
        original_len,
        filtered_len,
        filtered_system,
        filtered_messages,
    }))
}

async fn dry_run_select(state: &AppState, selector: &str) -> Result<ProjectState, Response> {
    let Some(persist) = state.persist() else {
        return Err(crate::web_base::persist_unavailable_response());
    };
    persist
        .select_project(selector, persist.host_machine())
        .await
        .map_err(crate::web_base::selection_response)
}

async fn dry_run_project(
    state: &AppState,
    selector: Option<&str>,
    session_id: &str,
) -> Result<Option<ProjectState>, Response> {
    if let Some(selector) = selector.map(str::trim).filter(|s| !s.is_empty()) {
        return dry_run_select(state, selector).await.map(Some);
    }
    let (Some(persist), Some(id)) = (
        state.persist(),
        crate::extract::signals::session_project(state, session_id).await,
    ) else {
        return Ok(None);
    };
    persist
        .project_state(id)
        .await
        .map_err(crate::web_base::persist_error_response)
}

async fn draft_scope(
    state: &AppState,
    draft: &FilterRuleCreate,
) -> Result<Option<ProjectState>, Response> {
    match draft.project_selector() {
        Some(selector) if !selector.trim().is_empty() => {
            dry_run_select(state, selector.trim()).await.map(Some)
        }
        _ => Ok(None),
    }
}

fn bad_draft(positional: usize, msg: &str) -> Response {
    filter_error_response(
        StatusCode::BAD_REQUEST,
        &format!("draft rule {positional}: {msg}"),
    )
    .into_response()
}

async fn build_dry_run_ruleset(
    state: &AppState,
    drafts: Option<Vec<FilterRuleCreate>>,
) -> Result<crate::filter::FilterConfig, Response> {
    let Some(drafts) = drafts else {
        return Ok((*state.filter_config.load_full()).clone());
    };
    let mut rules = Vec::with_capacity(drafts.len());
    for (idx, draft) in drafts.into_iter().enumerate() {
        let positional = idx + 1;
        let kind = crate::filter::service::parse_kind(&draft.kind)
            .map_err(|msg| bad_draft(positional, &msg))?;
        let action = crate::filter::service::parse_action(&draft.action)
            .map_err(|msg| bad_draft(positional, &msg))?;
        let project = draft_scope(state, &draft).await?;
        let rule_id = draft
            .id
            .as_deref()
            .and_then(|id| id.parse::<i64>().ok())
            .unwrap_or(-(positional as i64));
        let rule = crate::filter::FilterRule {
            id: rule_id,
            uuid: uuid::Uuid::new_v4(),
            kind,
            value: draft.value,
            enabled: draft.enabled,
            source: crate::filter::RuleSource::Ui,
            updated_at: chrono::Utc::now(),
            sort_order: idx as i32,
            action,
            text: draft.text,
            trigger_token: draft.trigger_token,
            inject_text: draft.inject_text,
            project_path: project.as_ref().map(|p| p.project_path.clone()),
            project_id: project.as_ref().map(|p| p.id),
            project_uuid: project.as_ref().map(|p| p.project_uuid),
            style_override: draft.style_override,
            title: crate::filter::normalize_title(draft.title),
        };
        rule.validate_structure()
            .map_err(|msg| filter_error_response(StatusCode::BAD_REQUEST, &msg).into_response())?;
        rules.push(rule);
    }
    Ok(crate::filter::FilterConfig { rules })
}

async fn load_dry_run_request(
    state: &AppState,
    request_id: u64,
) -> Result<(Bytes, String), (StatusCode, Json<FilterRuleErrorBody>)> {
    let in_memory = {
        let store = state.store.read().await;
        store.get(&RequestId::from_raw(request_id)).cloned()
    };
    if let Some(req) = in_memory {
        let body = req.request_body.clone().ok_or_else(|| {
            filter_error_response(
                StatusCode::NOT_FOUND,
                "request has no captured body to dry-run against",
            )
        })?;
        return Ok((body, req.session_id));
    }
    let body = load_dry_run_body_from_db(state, request_id).await?;
    Ok((body, persisted_session_id(state, request_id).await))
}

async fn persisted_session_id(state: &AppState, request_id: u64) -> String {
    let Some(persist) = state.persist() else {
        return String::new();
    };
    match persist.fetch_request_by_id(request_id).await {
        Ok(Some(req)) => req.session_id,
        Ok(None) => String::new(),
        Err(error) => {
            tracing::warn!(%error, request_id, "filter dry run: could not read the request's session");
            String::new()
        }
    }
}

async fn load_dry_run_body_from_db(
    state: &AppState,
    request_id: u64,
) -> Result<Bytes, (StatusCode, Json<FilterRuleErrorBody>)> {
    match load_request_body_from_db(state, request_id).await {
        Ok(Some((Some(b), _reconstructed))) => Ok(b),
        Ok(Some((None, _))) => Err(filter_error_response(
            StatusCode::NOT_FOUND,
            "request has no captured body to dry-run against",
        )),
        Ok(None) => Err(filter_error_response(
            StatusCode::NOT_FOUND,
            "no request with that id",
        )),
        Err(status) => Err(filter_error_response(
            status,
            "failed to load the captured request body",
        )),
    }
}
