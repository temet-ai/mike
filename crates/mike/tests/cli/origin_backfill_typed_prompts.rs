use std::process::Output;

use chrono::{DateTime, Duration, Utc};
use mike::store::test_support::{self, TestDbHandle};
use mike::wire::genuine::markers::MID_TURN_LEAD_IN;
use sqlx::PgPool;
use tokio::process::Command;

const MAIN_SYSTEM: &str = "You are Claude Code, Anthropic's official CLI for Claude.\n\
     You are an agent working with the user toward their goals, using the tools below.";
const AGENT_SYSTEM: &str = "You are Claude Code, Anthropic's official CLI for Claude.\n\
     You are an agent for Claude Code. Do what the caller asked and report back.";
const TYPED: &str = "the border on the active row is too thick";

struct Fixture {
    db: TestDbHandle,
    pool: PgPool,
    session_id: i64,
    project_id: i64,
    since: DateTime<Utc>,
}

struct Stored<'a> {
    minute: i64,
    origin: &'a str,
    author: &'a str,
    turn_type: &'a str,
    system: &'a str,
    prompt: &'a str,
    answer: &'a str,
    turn: Option<i64>,
}

impl Fixture {
    async fn new() -> anyhow::Result<Option<Self>> {
        let Some(db) = test_support::acquire_ephemeral_db().await? else {
            return Ok(None);
        };
        let pool = db.persist().await?.pool().clone();
        let project_id = test_support::seed_project(&pool, "typed-prompts").await?;
        let since =
            DateTime::from_timestamp_micros((Utc::now() - Duration::days(20)).timestamp_micros())
                .unwrap_or_else(Utc::now);
        let session_id = sqlx::query_scalar(
            "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen, kind)
             VALUES (gen_random_uuid(), $1, $2, $2, 'interactive') RETURNING id",
        )
        .bind(project_id)
        .bind(since)
        .fetch_one(&pool)
        .await?;
        Ok(Some(Self {
            db,
            pool,
            session_id,
            project_id,
            since,
        }))
    }

    async fn request(&self, stored: Stored<'_>) -> anyhow::Result<i64> {
        let envelope = serde_json::json!({
            "model": "claude-test",
            "max_tokens": 32000,
            "system": [{"type": "text", "text": stored.system}],
            "messages": [],
        });
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO requests.requests (
                 session_id, project_id, method_id, path, is_streaming, message_count,
                 is_tool_loop, status_id, params, last_user_message, human_prompt,
                 turn_type_id, turn_origin_id, author_kind_id, request_envelope,
                 created_at, completed_at, operator_turn_id)
             SELECT $1, $2, rm.id, '/v1/messages', true, 3, $6 = 'tool_loop', rs.id, '{}', $3, $3,
                    tt.id, o.id, ak.id, convert_to($4, 'UTF8'), $5, $5 + interval '20 seconds', $9
               FROM requests.methods rm, requests.statuses rs, requests.turn_types tt,
                    requests.turn_origins o, requests.author_kinds ak
              WHERE rm.code = 'POST' AND rs.code = 'complete' AND tt.code = $6
                AND o.code = $7 AND ak.code = $8
             RETURNING id",
        )
        .bind(self.session_id)
        .bind(self.project_id)
        .bind(stored.prompt)
        .bind(envelope.to_string())
        .bind(self.since + Duration::minutes(stored.minute))
        .bind(stored.turn_type)
        .bind(stored.origin)
        .bind(stored.author)
        .bind(stored.turn)
        .fetch_one(&self.pool)
        .await?;
        sqlx::query(
            "INSERT INTO responses.stream_blocks
                 (request_id, session_id, block_type_id, seq_ord, content, content_sha256, byte_size)
             SELECT $1, $2, bt.id, 0, $3, encode(sha256(convert_to($3, 'UTF8')), 'hex'),
                    octet_length($3)
               FROM responses.stream_block_types bt WHERE bt.code = 'text'",
        )
        .bind(id)
        .bind(self.session_id)
        .bind(stored.answer)
        .execute(&self.pool)
        .await?;
        Ok(id)
    }

    async fn turn(&self, start: i64, prompt: &str) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "WITH opened AS (
                 INSERT INTO memory.operator_turns
                        (session_id, project_id, start_request_id, end_request_id, user_prompt,
                         opened_by, created_at, closed_at, embedded_at)
                 SELECT $1, $2, r.id, r.id, $4, 'operator', r.created_at,
                        r.created_at + interval '10 minutes', r.created_at + interval '11 minutes'
                   FROM requests.requests r WHERE r.id = $3
                 RETURNING id)
             UPDATE requests.requests SET operator_turn_id = opened.id
               FROM opened WHERE requests.id = $3 RETURNING opened.id",
        )
        .bind(self.session_id)
        .bind(self.project_id)
        .bind(start)
        .bind(prompt)
        .fetch_one(&self.pool)
        .await?)
    }

    async fn run(&self, extra: &[&str]) -> anyhow::Result<Output> {
        let home = tempfile::tempdir()?;
        let output = Command::new(crate::mike_program::mike_program()?)
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path().join("config"))
            .env("XDG_STATE_HOME", home.path().join("state"))
            .env("MIKE_LOG_DIR", home.path())
            .env("MIKE_DATA_DIR", home.path())
            .env("MIKE_DATABASE_URL", &self.db.database_url)
            .current_dir(home.path())
            .args(["origin-backfill", "--since", &self.since.to_rfc3339()])
            .args(["--out", "report"])
            .args(extra)
            .output()
            .await?;
        anyhow::ensure!(
            output.status.success(),
            "origin-backfill failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(output)
    }
}

type TurnRow = (
    i64,
    i64,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
    Option<String>,
    Option<i64>,
);

async fn turns(fx: &Fixture) -> anyhow::Result<Vec<TurnRow>> {
    Ok(sqlx::query_as(
        "SELECT start_request_id, end_request_id, created_at, closed_at, final_assistant_text,
                outcome_evidence_request_id
           FROM memory.operator_turns WHERE session_id = $1 ORDER BY start_request_id",
    )
    .bind(fx.session_id)
    .fetch_all(&fx.pool)
    .await?)
}

async fn stored(fx: &Fixture) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT 'turn ' || to_jsonb(t)::text FROM memory.operator_turns t WHERE t.session_id = $1
         UNION ALL
         SELECT 'facts ' || (to_jsonb(f) - 'built_at')::text FROM memory.turn_facts f
          WHERE f.session_id = $1
         UNION ALL
         SELECT 'kind ' || to_jsonb(c)::text FROM prompt_kinds.classifications c WHERE c.session_id = $1
         UNION ALL
         SELECT 'request ' || jsonb_build_array(r.id, r.turn_origin_id, r.author_kind_id,
                                                r.agent_instance_id, r.operator_turn_id)::text
           FROM requests.requests r WHERE r.session_id = $1
          ORDER BY 1",
    )
    .bind(fx.session_id)
    .fetch_all(&fx.pool)
    .await?)
}

struct Seeded {
    first: i64,
    typed: i64,
    typed_loop: i64,
    agent: i64,
    next: i64,
    in_loop: i64,
}

async fn seed(fx: &Fixture) -> anyhow::Result<Seeded> {
    let main = |minute, turn_type, author, prompt, answer, turn| Stored {
        minute,
        origin: "primary",
        author,
        turn_type,
        system: MAIN_SYSTEM,
        prompt,
        answer,
        turn,
    };
    let first = fx
        .request(main(
            0,
            "user_prompt",
            "operator",
            "make the list denser",
            "Denser now.",
            None,
        ))
        .await?;
    let held_by = Some(fx.turn(first, "make the list denser").await?);
    let agents = |minute, turn_type, system, prompt, answer| Stored {
        minute,
        origin: "subagent",
        author: "agent",
        turn_type,
        system,
        prompt,
        answer,
        turn: held_by,
    };
    let agent = fx
        .request(agents(
            1,
            "user_prompt",
            AGENT_SYSTEM,
            "Look for the row style",
            "Found it.",
        ))
        .await?;
    let typed = fx
        .request(agents(
            3,
            "user_prompt",
            MAIN_SYSTEM,
            TYPED,
            "Looking at the border.",
        ))
        .await?;
    let typed_loop = fx
        .request(agents(4, "tool_loop", MAIN_SYSTEM, "", "Thinner border."))
        .await?;
    let next = fx
        .request(main(
            10,
            "user_prompt",
            "operator",
            "good, ship it",
            "Shipped.",
            None,
        ))
        .await?;
    let next_turn = fx.turn(next, "good, ship it").await?;
    let in_loop_text = format!("{MID_TURN_LEAD_IN} and check the footer");
    let in_loop = fx
        .request(main(
            12,
            "tool_loop",
            "operator",
            &in_loop_text,
            "Footer checked.",
            Some(next_turn),
        ))
        .await?;
    sqlx::query("UPDATE memory.operator_turns SET outcome_evidence_request_id = $2 WHERE id = $1")
        .bind(held_by)
        .bind(next)
        .execute(&fx.pool)
        .await?;
    Ok(Seeded {
        first,
        typed,
        typed_loop,
        agent,
        next,
        in_loop,
    })
}

#[tokio::test]
async fn typed_prompt_stored_as_a_subagents_gets_its_own_turn_with_facts() -> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let seeded = seed(&fx).await?;
    let before = stored(&fx).await?;
    let dry = String::from_utf8(fx.run(&[]).await?.stdout)?;
    assert_eq!(stored(&fx).await?, before, "a dry run writes nothing");

    fx.run(&["--execute"]).await?;
    let minute = |n| fx.since + Duration::minutes(n);
    assert_eq!(
        turns(&fx).await?,
        [
            (
                seeded.first,
                seeded.first,
                minute(0),
                Some(minute(3)),
                Some("Denser now.\n\nFound it.".to_string()),
                Some(seeded.typed),
            ),
            (
                seeded.typed,
                seeded.typed_loop,
                minute(3),
                Some(minute(10)),
                Some("Looking at the border.\n\nThinner border.".to_string()),
                Some(seeded.next),
            ),
            (
                seeded.next,
                seeded.next,
                minute(10),
                Some(minute(12)),
                Some("Shipped.".to_string()),
                Some(seeded.in_loop),
            ),
            (
                seeded.in_loop,
                seeded.in_loop,
                minute(12),
                Some(minute(20)),
                Some("Footer checked.".to_string()),
                None,
            ),
        ],
        "the typed prompt starts a turn of its own, dated when it was typed"
    );
    assert!(dry.contains("(1 typed prompts without a turn"), "{dry}");
    assert!(
        dry.contains("1 prompts typed into a tool loop without a turn"),
        "{dry}"
    );

    let labels: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
        "SELECT r.id, o.code, a.code, k.code
           FROM requests.requests r
           JOIN requests.turn_origins o ON o.id = r.turn_origin_id
           JOIN requests.author_kinds a ON a.id = r.author_kind_id
           LEFT JOIN prompt_kinds.classifications c ON c.request_id = r.id
           LEFT JOIN prompt_kinds.kinds k ON k.id = c.kind_id
          WHERE r.id = ANY($1) ORDER BY r.id",
    )
    .bind(vec![seeded.typed, seeded.agent])
    .fetch_all(&fx.pool)
    .await?;
    assert_eq!(
        labels,
        [
            (seeded.agent, "subagent".into(), "agent".into(), None),
            (
                seeded.typed,
                "primary".into(),
                "operator".into(),
                Some("operator".into())
            ),
        ],
        "the agent's own request stays an agent's"
    );
    let facts: Vec<(i64, String, bool)> = sqlx::query_as(
        "SELECT t.start_request_id, f.prompt_kind, t.embedded_at IS NULL
           FROM memory.operator_turns t JOIN memory.turn_facts f ON f.operator_turn_id = t.id
          WHERE t.start_request_id = ANY($1) ORDER BY t.start_request_id",
    )
    .bind(vec![seeded.first, seeded.typed, seeded.in_loop])
    .fetch_all(&fx.pool)
    .await?;
    assert_eq!(
        facts,
        [
            (seeded.first, "genuine".into(), true),
            (seeded.typed, "genuine".into(), true),
            (seeded.in_loop, "genuine".into(), true)
        ],
        "each changed turn has facts and waits to be embedded"
    );

    let after = stored(&fx).await?;
    let again = String::from_utf8(fx.run(&["--execute"]).await?.stdout)?;
    assert_eq!(stored(&fx).await?, after, "a second run changes nothing");
    assert!(again.contains("0 re-labelled, 0 turns opened"), "{again}");
    fx.db.cleanup().await?;
    Ok(())
}
