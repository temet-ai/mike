use mike::store::persistence::rehydrate::{
    PageWindow, SessionListFilterParams, list_sessions_paginated_filtered,
};
use mike::types::SortOrder;

use crate::store::rehydrate::support::{seed_project, seed_session, shared_pool, unique};

async fn searched_ids(pool: &sqlx::PgPool, search: &str) -> anyhow::Result<Vec<String>> {
    let rows = list_sessions_paginated_filtered(
        pool,
        SessionListFilterParams {
            window: PageWindow {
                offset: 0,
                limit: 200,
                order: SortOrder::Desc,
                date_from: None,
                date_to: None,
                cursor: None,
            },
            search: Some(search),
            min_request_count: None,
            project_id: None,
            machine: None,
            launchers: &[],
            issue: None,
        },
    )
    .await?;
    Ok(rows.into_iter().map(|row| row.session_id).collect())
}

#[tokio::test]
async fn session_search_by_id_prefix_of_four_or_more_characters_finds_the_session()
-> anyhow::Result<()> {
    let Some(pool) = shared_pool().await? else {
        return Ok(());
    };
    let project_id = seed_project(&pool, &unique("id-prefix-search")).await?;
    let session_uuid = uuid::Uuid::new_v4();
    seed_session(&pool, session_uuid, project_id).await?;
    let id = session_uuid.to_string();

    assert!(searched_ids(&pool, &id[..8]).await?.contains(&id));
    assert!(
        searched_ids(&pool, &id[..8].to_uppercase())
            .await?
            .contains(&id)
    );
    assert!(searched_ids(&pool, &id).await?.contains(&id));
    Ok(())
}
