use super::*;

pub(crate) struct InFlightFilter<'a> {
    pub(crate) session: Option<&'a str>,
    pub(crate) prompt_sha256: Option<&'a str>,
}

pub(crate) async fn in_flight_summaries(
    state: &AppState,
    filter: &InFlightFilter<'_>,
) -> Vec<RequestSummary> {
    let Some(persist) = state.persist() else {
        return Vec::new();
    };
    let store = state.store.read().await;
    let mut held: Vec<&InterceptedRequest> = store
        .recent(usize::MAX)
        .into_iter()
        .filter(|req| persist.request_row_pending(req.id))
        .filter(|req| {
            filter
                .session
                .is_none_or(|session| req.session_id.eq_ignore_ascii_case(session))
                && filter
                    .prompt_sha256
                    .is_none_or(|sha| req.system_prompt.prompt_sha256.as_deref() == Some(sha))
        })
        .collect();
    held.sort_by_key(|req| std::cmp::Reverse((req.created_at, req.id.as_u64())));
    held.into_iter().map(RequestSummary::from).collect()
}

pub(crate) fn merge_in_flight(
    written: Vec<RequestSummary>,
    in_flight: Vec<RequestSummary>,
    order: SortOrder,
    page: (bool, usize),
) -> Vec<RequestSummary> {
    let (first_page, limit) = page;
    let known: std::collections::HashSet<u64> = written.iter().map(|r| r.id).collect();
    let in_flight: Vec<RequestSummary> = in_flight
        .into_iter()
        .filter(|r| !known.contains(&r.id))
        .collect();
    match order {
        SortOrder::Desc if first_page => in_flight.into_iter().chain(written).collect(),
        SortOrder::Asc if written.len() < limit => written
            .into_iter()
            .chain(in_flight.into_iter().rev())
            .collect(),
        _ => written,
    }
}

pub(crate) async fn held_request(state: &AppState, id: u64) -> Option<InterceptedRequest> {
    let persist = state.persist()?;
    let key = crate::store::models::RequestId::from_raw(id);
    if !persist.request_row_pending(key) {
        return None;
    }
    state.store.read().await.get(&key).cloned()
}

pub(crate) fn held_stream_blocks(
    req: &InterceptedRequest,
) -> Vec<crate::store::models::StreamBlockDto> {
    let mut blocks: Vec<crate::store::models::StreamBlockDto> = req
        .stream_blocks
        .iter()
        .map(|b| crate::store::models::StreamBlockDto {
            seq_ord: b.seq_ord,
            content: b.content.clone(),
            byte_size: i32::try_from(b.content.len()).unwrap_or(i32::MAX),
            content_sha256: b.content_sha256.clone(),
            block_type: b.block_type.clone(),
            signature: b.signature.clone(),
            wire_tool_use_id: b.wire_tool_use_id.clone(),
            arrived_at: b.arrived_at,
        })
        .collect();
    blocks.sort_by_key(|b| b.seq_ord);
    blocks
}
