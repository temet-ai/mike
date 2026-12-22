use super::{PersistError, PersistHandle};
use super::{content_search, reconstruct, rehydrate};
use crate::store::models::InterceptedRequest;

impl PersistHandle {
    pub async fn fetch_session_summary(
        &self,
        session_db_id: i64,
    ) -> Result<Option<rehydrate::SessionSummaryRow>, PersistError> {
        crate::metrics::time_db(
            "fetch_session_summary",
            rehydrate::fetch_session_summary(&self.pool, session_db_id),
        )
        .await
    }
    pub async fn fetch_session_prompt_roster(
        &self,
        session_db_id: i64,
    ) -> Result<(Vec<rehydrate::PromptRosterRow>, bool), PersistError> {
        crate::metrics::time_db(
            "fetch_session_prompt_roster",
            rehydrate::fetch_session_prompt_roster(&self.pool, session_db_id),
        )
        .await
    }
    pub async fn fetch_session_model_breakdown(
        &self,
        session_db_id: i64,
    ) -> Result<Vec<rehydrate::ModelBreakdownRow>, PersistError> {
        crate::metrics::time_db(
            "fetch_session_model_breakdown",
            rehydrate::fetch_session_model_breakdown(&self.pool, session_db_id),
        )
        .await
    }
    pub async fn fetch_session_token_usage(
        &self,
        session_db_id: i64,
    ) -> Result<Vec<rehydrate::SessionModelTokenUsageRow>, PersistError> {
        crate::metrics::time_db(
            "fetch_session_token_usage",
            rehydrate::fetch_session_token_usage(&self.pool, session_db_id),
        )
        .await
    }
    pub async fn fetch_request_by_id(
        &self,
        request_id: u64,
    ) -> Result<Option<InterceptedRequest>, PersistError> {
        crate::metrics::time_db(
            "fetch_request_by_id",
            rehydrate::fetch_request_by_id(&self.pool, request_id),
        )
        .await
    }
    pub async fn fetch_request_body_by_id(
        &self,
        request_id: u64,
    ) -> Result<Option<reconstruct::ServedBody>, PersistError> {
        crate::metrics::time_db(
            "fetch_request_body_by_id",
            rehydrate::fetch_request_body_by_id(&self.pool, request_id),
        )
        .await
    }
    pub async fn fetch_request_sent_body_by_id(
        &self,
        request_id: u64,
    ) -> Result<Option<bytes::Bytes>, PersistError> {
        crate::metrics::time_db(
            "fetch_request_sent_body_by_id",
            rehydrate::fetch_request_sent_body_by_id(&self.pool, request_id),
        )
        .await
    }
    pub async fn fetch_response_body_by_id(
        &self,
        request_id: u64,
    ) -> Result<Option<bytes::Bytes>, PersistError> {
        crate::metrics::time_db(
            "fetch_response_body_by_id",
            rehydrate::fetch_response_body_by_id(&self.pool, request_id),
        )
        .await
    }
    pub async fn fetch_response_bodies_batch(
        &self,
        request_ids: &[i64],
    ) -> Result<std::collections::HashMap<i64, bytes::Bytes>, PersistError> {
        crate::metrics::time_db(
            "fetch_response_bodies_batch",
            rehydrate::fetch_response_bodies_batch(&self.pool, request_ids),
        )
        .await
    }
    pub async fn fetch_request_bodies_batch(
        &self,
        request_ids: &[i64],
    ) -> Result<std::collections::HashMap<i64, bytes::Bytes>, PersistError> {
        crate::metrics::time_db(
            "fetch_request_bodies_batch",
            rehydrate::fetch_request_bodies_batch(&self.pool, request_ids),
        )
        .await
    }
    pub async fn find_first_appearance_messages(
        &self,
        session_db_id: i64,
        request_ids: &[i64],
        needle: &str,
        case_sensitive: bool,
    ) -> Result<Vec<rehydrate::FirstAppearanceMessage>, PersistError> {
        crate::metrics::time_db(
            "find_first_appearance_messages",
            rehydrate::find_first_appearance_messages(
                &self.pool,
                session_db_id,
                request_ids,
                needle,
                case_sensitive,
            ),
        )
        .await
    }
    pub async fn find_own_search_tool_use_ids(
        &self,
        request_ids: &[i64],
        needle: &str,
        case_sensitive: bool,
        tool_name_suffixes: &[String],
    ) -> Result<Vec<String>, PersistError> {
        crate::metrics::time_db(
            "find_own_search_tool_use_ids",
            rehydrate::find_own_search_tool_use_ids(
                &self.pool,
                request_ids,
                needle,
                case_sensitive,
                tool_name_suffixes,
            ),
        )
        .await
    }

    pub async fn find_own_search_request_ids(
        &self,
        request_ids: &[i64],
        needle: &str,
        case_sensitive: bool,
        tool_name_suffixes: &[String],
    ) -> Result<Vec<i64>, PersistError> {
        crate::metrics::time_db(
            "find_own_search_request_ids",
            rehydrate::find_own_search_request_ids(
                &self.pool,
                request_ids,
                needle,
                case_sensitive,
                tool_name_suffixes,
            ),
        )
        .await
    }
    pub async fn search_content(
        &self,
        query: &content_search::ContentQuery,
        project_id: Option<i64>,
        page: &content_search::PageRequest,
    ) -> Result<content_search::ContentSearchPage, PersistError> {
        crate::metrics::time_db(
            "search_content",
            content_search::search_content(&self.pool, query, project_id, page),
        )
        .await
    }
    pub async fn fetch_session_request_summaries_paginated(
        &self,
        session_db_id: i64,
        offset: usize,
        limit: usize,
        order: crate::types::SortOrder,
    ) -> Result<
        (
            Vec<crate::store::request_summary::RequestSummaryView>,
            usize,
        ),
        PersistError,
    > {
        crate::metrics::time_db("fetch_session_request_summaries_paginated", async move {
            let (requests, total_seen) = rehydrate::fetch_session_request_summaries_paginated(
                &self.pool,
                session_db_id,
                offset,
                limit,
                order,
            )
            .await?;
            let total = match total_seen {
                Some(n) => n,
                None => rehydrate::count_session_requests(&self.pool, session_db_id).await?,
            };
            Ok((requests, total))
        })
        .await
    }
}
