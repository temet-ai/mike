use serde_json::Value;
use uuid::Uuid;

use super::fixtures_tests::Db;

const CHECK: &str = "injection_repeats";

struct Session<'d> {
    db: &'d Db,
    uuid: Uuid,
    requests: Vec<i64>,
}

impl<'d> Session<'d> {
    async fn with_prompts(db: &'d Db, prompts: usize) -> anyhow::Result<Self> {
        let uuid = Uuid::new_v4();
        let session = db.session(uuid, "1 minute").await?;
        let requests = sqlx::query_scalar(
            "INSERT INTO requests.requests (
                 session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop,
                 status_id, params, last_user_message, human_prompt, turn_type_id, turn_origin_id,
                 request_headers)
             SELECT $1, $2, rm.id, '/v1/messages', true, 1, false, rs.id, '{}'::jsonb, '',
                    'go on', rtt.id, rto.id, jsonb_build_array(jsonb_build_array(
                        'x-claude-code-prompt-id', 'prompt-' || ((n + 1) / 2)))
               FROM requests.methods rm, requests.statuses rs, requests.turn_types rtt,
                    requests.turn_origins rto, generate_series(1, $3 * 2) n
              WHERE rm.code = 'POST' AND rs.code = 'complete' AND rtt.code = 'user_prompt'
                AND rto.code = 'primary'
              ORDER BY n
             RETURNING id",
        )
        .bind(session)
        .bind(db.project)
        .bind(i32::try_from(prompts)?)
        .fetch_all(db.handle.pool())
        .await?;
        Ok(Self { db, uuid, requests })
    }

    fn request(&self, prompt: usize) -> anyhow::Result<i64> {
        self.requests
            .get(prompt * 2 - 1)
            .copied()
            .ok_or_else(|| anyhow::anyhow!("prompt {prompt} was not seeded"))
    }

    async fn block(
        &self,
        prompt: usize,
        (source, carrier): (&str, &str),
        repeat_of: Option<usize>,
    ) -> anyhow::Result<()> {
        let repeat_of = repeat_of.map(|prompt| self.request(prompt)).transpose()?;
        sqlx::query(
            "INSERT INTO requests.injected_blocks (session_uuid, request_id, root_request_id,
                 source, content_sha256, carrier, repeat_of_request_id)
             VALUES ($1, $2, $3, $4, 'same', $5, $6)",
        )
        .bind(self.uuid)
        .bind(self.request(prompt)?)
        .bind(self.request(1)?)
        .bind(source)
        .bind(carrier)
        .bind(repeat_of)
        .execute(self.db.handle.pool())
        .await?;
        Ok(())
    }
}

async fn reported(db: &Db) -> anyhow::Result<Vec<(String, Value, Value)>> {
    Ok(db
        .findings(CHECK)
        .await?
        .into_iter()
        .map(|found| {
            let evidence = &found.evidence;
            let (count, newest) = (&evidence["repeats"], &evidence["newest_request_id"]);
            (found.resource.clone(), count.clone(), newest.clone())
        })
        .collect())
}

#[tokio::test]
async fn injection_repeats_card_or_lesson_after_more_than_ten_prompts_reports_nothing()
-> anyhow::Result<()> {
    let db = Db::boot().await?;
    for carried in [
        ("memory-keeper", "proxy"),
        ("memory-keeper", "client"),
        ("proxy-lessons", "proxy"),
    ] {
        let session = Session::with_prompts(&db, 23).await?;
        session.block(1, carried, None).await?;
        session.block(12, carried, Some(1)).await?;
        session.block(23, carried, Some(23)).await?;
    }
    assert_eq!(reported(&db).await?, []);
    db.cleanup().await
}

#[tokio::test]
async fn injection_repeats_too_soon_after_a_meant_one_reports_that_one() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let session = Session::with_prompts(&db, 22).await?;
    let card = ("memory-keeper", "client");
    session.block(1, card, None).await?;
    session.block(12, card, Some(1)).await?;
    session.block(22, card, Some(1)).await?;
    let newest = session.request(22)?;
    assert_eq!(
        reported(&db).await?,
        [(
            "memory-keeper repeated by client".to_owned(),
            1.into(),
            newest.into()
        )]
    );
    db.cleanup().await
}

#[tokio::test]
async fn injection_repeats_other_block_repeated_after_ten_prompts_is_still_reported()
-> anyhow::Result<()> {
    let db = Db::boot().await?;
    let session = Session::with_prompts(&db, 12).await?;
    let briefing = ("proxy-workspace-briefing", "proxy");
    session.block(1, briefing, None).await?;
    session.block(12, briefing, Some(1)).await?;
    let found = reported(&db).await?;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, "proxy-workspace-briefing repeated by proxy");
    db.cleanup().await
}
