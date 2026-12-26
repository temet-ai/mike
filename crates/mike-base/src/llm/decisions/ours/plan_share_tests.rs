use serde_json::json;

use crate::llm::claude::plan_share::read;
use crate::llm::decisions::outcome_sync_support_tests::Env;

#[tokio::test]
async fn the_share_is_the_larger_limit_of_the_accounts_newest_reply_until_it_starts_over()
-> anyhow::Result<()> {
    let Some(env) = Env::boot(4).await? else {
        return Ok(());
    };
    let share = async |account: Option<&str>| {
        read(&env.handle, account, 100)
            .await
            .map(|reading| reading.map(|reading| reading.share))
    };
    assert_eq!(share(Some("mine")).await?, None);
    let reply =
        |account: &str, (hours, hours_over): (&str, i64), (week, week_over): (&str, i64)| {
            json!([
                ["anthropic-organization-id", account],
                ["anthropic-ratelimit-unified-5h-utilization", hours],
                [
                    "anthropic-ratelimit-unified-5h-reset",
                    hours_over.to_string()
                ],
                ["anthropic-ratelimit-unified-7d-utilization", week],
                [
                    "anthropic-ratelimit-unified-7d-reset",
                    week_over.to_string()
                ],
            ])
        };
    let later = chrono::Utc::now().timestamp() + 3_600;
    let past = later - 7_200;
    let replies = [
        reply("mine", ("0.10", later), ("0.90", later)),
        reply("mine", ("0.62", later), ("0.31", later)),
        reply("other", ("0.85", past), ("0.30", later)),
        reply("past", ("0.97", past), ("0.99", past)),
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
    assert_eq!(share(Some("mine")).await?, Some(0.62));
    assert_eq!(share(Some("other")).await?, Some(0.30));
    assert_eq!(share(Some("past")).await?, None);
    assert_eq!(share(None).await?, Some(0.30));
    env.finish().await
}
