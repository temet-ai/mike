use super::*;
use crate::web_base::body_search::TextMatch;

const BOTH_SIDES: [FindTextSource; 2] = [FindTextSource::Request, FindTextSource::Response];

#[derive(Default)]
struct SideScan {
    count: u64,
    found: Vec<TextMatch>,
}

pub(crate) async fn find_text_named_source(
    state: &AppState,
    rid: u64,
    params: &FindTextMatchParams<'_>,
) -> Result<Json<FindTextUnifiedResponse>, FindTextFailure> {
    let body = side_body(state, rid, params.source).await?;
    let request = scoped_request(state, rid).await?;
    let side = scan_side(body.as_ref(), params);
    Ok(Json(FindTextUnifiedResponse {
        needle: params.needle.to_owned(),
        case_sensitive: params.case_sensitive,
        context_bytes: params.context_bytes,
        full_match_count: Some(side.count),
        matches_truncated: side.count > side.found.len() as u64,
        matches: side_matches(rid, &request.session_id, params.source, side.found).collect(),
        ..Default::default()
    }))
}

pub(crate) async fn find_text_both_sides(
    state: &AppState,
    rid: u64,
    params: &FindTextMatchParams<'_>,
) -> Result<Json<FindTextUnifiedResponse>, FindTextFailure> {
    let request = scoped_request(state, rid).await?;
    let response_pending = matches!(request.status, RequestStatus::Pending);
    let mut sides = [SideScan::default(), SideScan::default()];
    let mut notes = Vec::new();
    for (side, source) in sides.iter_mut().zip(BOTH_SIDES) {
        if source == FindTextSource::Response && response_pending {
            notes.push(format!(
                "the response to request {rid} is still pending and was not searched; search \
                 again once it has arrived"
            ));
            continue;
        }
        let body = side_body(state, rid, source).await?;
        if body.is_none() {
            notes.push(format!(
                "no {} body is stored for request {rid}, so that side was not searched",
                source.as_wire_str()
            ));
        }
        *side = scan_side(body.as_ref(), params);
    }

    let full_count = sides[0].count + sides[1].count;
    let kept = share_cap(
        params.max_matches as usize,
        [sides[0].found.len(), sides[1].found.len()],
    );
    let matches: Vec<UnifiedTextMatch> = sides
        .into_iter()
        .zip(BOTH_SIDES)
        .zip(kept)
        .flat_map(|((side, source), keep)| {
            side_matches(rid, &request.session_id, source, side.found).take(keep)
        })
        .collect();
    Ok(Json(FindTextUnifiedResponse {
        needle: params.needle.to_owned(),
        case_sensitive: params.case_sensitive,
        context_bytes: params.context_bytes,
        full_match_count: (!response_pending).then_some(full_count),
        matches_truncated: full_count > matches.len() as u64,
        matches,
        scan_complete: Some(!response_pending),
        coverage_note: (!notes.is_empty()).then(|| notes.join("; ")),
        ..Default::default()
    }))
}

fn share_cap(cap: usize, found: [usize; 2]) -> [usize; 2] {
    let first = found[0].min(cap.saturating_sub(found[1]).max(cap / 2));
    [first, found[1].min(cap - first)]
}

async fn scoped_request(state: &AppState, rid: u64) -> Result<InterceptedRequest, FindTextFailure> {
    let Some(handle) = state.persist() else {
        return Err(find_text_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "persistence unavailable — cannot resolve session_id for request",
        ));
    };
    match handle.fetch_request_by_id(rid).await {
        Ok(Some(request)) => Ok(request),
        Ok(None) => Err(request_not_found(rid)),
        Err(e) => {
            tracing::warn!(error = %e, request_id = rid, "find_text: session lookup failed");
            Err(find_text_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "session lookup failed",
            ))
        }
    }
}

async fn side_body(
    state: &AppState,
    rid: u64,
    source: FindTextSource,
) -> Result<Option<Bytes>, FindTextFailure> {
    match resolve_body_for_find(state, rid, source).await {
        Ok(Some(body)) => Ok(body),
        Ok(None) => Err(request_not_found(rid)),
        Err(status) => Err(find_text_error(status, "body lookup failed")),
    }
}

fn request_not_found(rid: u64) -> FindTextFailure {
    find_text_error(
        StatusCode::NOT_FOUND,
        &format!("request id {rid} not found"),
    )
}

fn scan_side(body: Option<&Bytes>, params: &FindTextMatchParams<'_>) -> SideScan {
    let Some(text) = body.and_then(|bytes| std::str::from_utf8(bytes).ok()) else {
        return SideScan::default();
    };
    let (count, found) = crate::web_base::body_search::find_in_str(
        text,
        params.needle,
        params.case_sensitive,
        params.context_bytes,
        params.max_matches,
    );
    SideScan { count, found }
}

fn side_matches(
    rid: u64,
    session_id: &str,
    source: FindTextSource,
    found: Vec<TextMatch>,
) -> impl Iterator<Item = UnifiedTextMatch> {
    found.into_iter().map(move |m| UnifiedTextMatch {
        request_id: rid,
        message_ord: None,
        session_id: session_id.to_owned(),
        source: source.as_wire_str(),
        byte_offset: m.byte_offset,
        match_length: m.match_length,
        line: m.line,
        column: m.column,
        before: m.before,
        matched: m.matched,
        after: m.after,
    })
}

#[cfg(test)]
#[path = "search_request_tests.rs"]
mod search_request_tests;
