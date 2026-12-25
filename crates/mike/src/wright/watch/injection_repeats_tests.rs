use serde_json::Value;
use uuid::Uuid;

use super::fixtures_tests::Db;

const CHECK: &str = "injection_repeats";
const CARD: (&str, &str) = ("memory-keeper", "client");

#[derive(Clone, Copy)]
enum Sent {
    First(usize),
    Again(usize),
    NotStoredYet,
}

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

    fn request(&self, sent: Sent) -> i64 {
        let place = match sent {
            Sent::First(prompt) => prompt * 2 - 2,
            Sent::Again(prompt) => prompt * 2 - 1,
            Sent::NotStoredYet => usize::MAX,
        };
        self.requests.get(place).copied().unwrap_or(i64::MAX)
    }

    async fn in_a_tool_loop(&self, sent: &[Sent]) -> anyhow::Result<()> {
        let requests: Vec<i64> = sent.iter().map(|sent| self.request(*sent)).collect();
        sqlx::query(
            "UPDATE requests.requests SET is_tool_loop = true, human_prompt = ''
              WHERE id = ANY($1)",
        )
        .bind(requests)
        .execute(self.db.handle.pool())
        .await?;
        Ok(())
    }

    async fn typed_in_a_tool_loop(&self, prompt: usize) -> anyhow::Result<()> {
        sqlx::query("UPDATE requests.requests SET is_tool_loop = true WHERE id = ANY($1)")
            .bind([Sent::First(prompt), Sent::Again(prompt)].map(|sent| self.request(sent)))
            .execute(self.db.handle.pool())
            .await?;
        Ok(())
    }

    async fn block(
        &self,
        sent: Sent,
        (source, carrier): (&str, &str),
        repeat_of: Option<Sent>,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO requests.injected_blocks (session_uuid, request_id, root_request_id,
                 source, content_sha256, carrier, repeat_of_request_id)
             VALUES ($1, $2, $3, $4, 'same', $5, $6)",
        )
        .bind(self.uuid)
        .bind(self.request(sent))
        .bind(self.request(Sent::First(1)))
        .bind(source)
        .bind(carrier)
        .bind(repeat_of.map(|sent| self.request(sent)))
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

const FIRST: Option<Sent> = Some(Sent::First(1));

#[tokio::test]
async fn injection_repeats_card_or_lesson_after_more_than_ten_prompts_reports_nothing()
-> anyhow::Result<()> {
    let db = Db::boot().await?;
    for carried in [CARD, ("memory-keeper", "proxy"), ("proxy-lessons", "proxy")] {
        let session = Session::with_prompts(&db, 23).await?;
        session.block(Sent::First(1), carried, None).await?;
        session.block(Sent::First(12), carried, FIRST).await?;
        let itself = Some(Sent::First(23));
        session.block(Sent::First(23), carried, itself).await?;
    }
    let sent_again = Session::with_prompts(&db, 12).await?;
    sent_again.block(Sent::First(1), CARD, None).await?;
    sent_again.block(Sent::First(12), CARD, FIRST).await?;
    sent_again.block(Sent::Again(12), CARD, FIRST).await?;

    let running = Session::with_prompts(&db, 11).await?;
    running.block(Sent::First(1), CARD, None).await?;
    running.block(Sent::NotStoredYet, CARD, FIRST).await?;

    let typed_over_a_tool = Session::with_prompts(&db, 1).await?;
    typed_over_a_tool.typed_in_a_tool_loop(1).await?;
    typed_over_a_tool.block(Sent::First(1), CARD, None).await?;
    typed_over_a_tool.block(Sent::Again(1), CARD, FIRST).await?;

    let typed_in_a_loop = Session::with_prompts(&db, 12).await?;
    let loops = [5, 6].map(|n| [Sent::First(n), Sent::Again(n)]).concat();
    typed_in_a_loop.in_a_tool_loop(&loops).await?;
    typed_in_a_loop.block(Sent::First(1), CARD, None).await?;
    typed_in_a_loop.block(Sent::First(12), CARD, FIRST).await?;

    assert_eq!(reported(&db).await?, []);
    db.cleanup().await
}

#[tokio::test]
async fn injection_repeats_too_soon_after_a_meant_one_reports_that_one() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let session = Session::with_prompts(&db, 22).await?;
    session.block(Sent::First(1), CARD, None).await?;
    session.block(Sent::First(12), CARD, FIRST).await?;
    session.block(Sent::First(22), CARD, FIRST).await?;
    let expected = (
        "memory-keeper repeated by client".to_owned(),
        1.into(),
        session.request(Sent::First(22)).into(),
    );
    assert_eq!(reported(&db).await?, [expected]);
    db.cleanup().await
}

#[tokio::test]
async fn injection_repeats_second_copy_in_one_turn_or_of_another_block_is_reported()
-> anyhow::Result<()> {
    let db = Db::boot().await?;
    let session = Session::with_prompts(&db, 12).await?;
    session.in_a_tool_loop(&[Sent::Again(12)]).await?;
    session.block(Sent::First(1), CARD, None).await?;
    session.block(Sent::First(12), CARD, FIRST).await?;
    session.block(Sent::Again(12), CARD, FIRST).await?;

    let lessons = Session::with_prompts(&db, 12).await?;
    lessons
        .block(Sent::First(1), ("proxy-lessons", "proxy"), None)
        .await?;
    for _ in 0..2 {
        lessons
            .block(Sent::First(12), ("proxy-lessons", "proxy"), FIRST)
            .await?;
    }

    let briefing = ("proxy-workspace-briefing", "proxy");
    session.block(Sent::First(1), briefing, None).await?;
    session.block(Sent::First(12), briefing, FIRST).await?;

    let mut found: Vec<(String, Value)> = reported(&db)
        .await?
        .into_iter()
        .map(|(resource, count, _)| (resource, count))
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    let expected = [
        "memory-keeper repeated by client",
        "proxy-lessons repeated by proxy",
        "proxy-workspace-briefing repeated by proxy",
    ]
    .map(|resource| (resource.to_owned(), Value::from(1)));
    assert_eq!(found, expected);
    db.cleanup().await
}
