use serde_json::json;

use crate::llm::claude::plan_share::read;
use crate::llm::decisions::outcome_sync_support_tests::Env;

#[tokio::test]
async fn the_share_is_the_larger_limit_of_the_accounts_newest_reply_until_it_starts_over()
-> anyhow::Result<()> {
    let Some(env) = Env::boot(4).await? else {
        return Ok(());
    };
    assert_eq!(read(&env.handle, Some("mine")).await?, None);
    let reply = |account: &str, five_hours: &str, week: &str, starts_over: i64| {
        json!([
            ["anthropic-organization-id", account],
            ["anthropic-ratelimit-unified-5h-utilization", five_hours],
            ["anthropic-ratelimit-unified-7d-utilization", week],
            [
                "anthropic-ratelimit-unified-7d-reset",
                starts_over.to_string()
            ],
        ])
    };
    let later = chrono::Utc::now().timestamp() + 3_600;
    let replies = [
        reply("mine", "0.10", "0.90", later),
        reply("mine", "0.31", "0.62", later),
        reply("other", "0.0", "0.05", later),
        reply("past", "0.97", "0.99", later - 7_200),
    ];
    sqlx::query(
        "INSERT INTO responses.responses
             (request_id, response_status, response_headers, response_body, completed_at,
              persisted_at)
         SELECT r.id, 200, given.headers, ''::bytea, now(), now()
           FROM unnest($1::jsonb[]) WITH ORDINALITY given (headers, n)
           JOIN (SELECT id, row_number() OVER (ORDER BY id) AS n FROM requests.requests) r
             ON r.n = given.n
          ORDER BY given.n",
    )
    .bind(&replies[..])
    .execute(env.handle.pool())
    .await?;
    assert_eq!(read(&env.handle, Some("mine")).await?, Some(0.62));
    assert_eq!(read(&env.handle, Some("past")).await?, None);
    assert_eq!(read(&env.handle, None).await?, Some(0.05));
    env.finish().await
}
