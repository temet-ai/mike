use uuid::Uuid;

use super::*;
use crate::store::persistence::test_support::{
    TestDb, TestDbHandle, seed_project, seed_session_turns,
};

const FIRST: &str = "show the red marker on the map";
const AGAIN: &str = "show the red marker on the map now";
const ADDED: &str = "also show the wind arrows";
const ANOTHER_WAY: &str = "where did the boat go yesterday";
const TYPED_SQL: &str = "WITH said AS (
    UPDATE memory.operator_turns t SET user_prompt = g.words, opened_by = 'operator'
      FROM unnest($1::bigint[], $2::text[]) AS g(id, words)
     WHERE t.id = g.id RETURNING t.id, t.session_id)
INSERT INTO memory.turn_facts (
       operator_turn_id, session_id, builder_version, built_at, max_request_id, prompt_kind,
       prompt_kind_at_close, next_state, next_state_at_close, text_chars, text_cut_at, aborted,
       interrupted, close_cause, ended_on, ended_on_version)
SELECT id, session_id, 'v', now(), 1, 'genuine', 'genuine', 'pending', 'pending', 0, 0, false,
       false, 'next_prompt', 'none', 'v'
  FROM said";
const CHUNK_SQL: &str = "INSERT INTO memory.operator_turn_chunks
       (turn_id, chunk_idx, chunk_role_id, chunk_text, chunk_embedding, embedding_model)
SELECT g.turn_id, 0, r.id, g.words,
       (ARRAY[g.towards] || array_fill(0.5::real, ARRAY[767]))::vector, g.model
  FROM unnest($1::bigint[], $2::text[], $3::real[], $4::text[]) AS g(turn_id, words, towards, model),
       memory.chunk_roles r
 WHERE r.code = 'prompt'";
// Include review-only observations. As in learning_evidence, only the
// latest revision counts, even when an older answer becomes true again.
const STANDING_SQL: &str = "SELECT source, target FROM (
    SELECT DISTINCT ON (variant, axis, source, source_version, source_key)
           id, source, target, withdrawn
      FROM decisions.learning_examples
     WHERE point = 'repeats_group' AND item_key = $1
     ORDER BY variant, axis, source, source_version, source_key, revision DESC
) current_examples
 WHERE NOT withdrawn AND decisions.learning_example_stands(id)
 ORDER BY id";
const RESOLVED_SQL: &str = "SELECT value, conflicting FROM decisions.resolved_evidence
 WHERE point = 'repeats_group' AND item_key = $1";

const ANSWERED_SQL: &str =
    "UPDATE memory.turn_facts SET text_chars = $2 WHERE operator_turn_id = $1";
const BOTH_FOLLOW_SQL: &str = "UPDATE requests.requests r SET predecessor_request_id = earlier.id
  FROM memory.operator_turns t
 CROSS JOIN LATERAL (
       SELECT min(o.start_request_id) AS id
         FROM memory.operator_turns o WHERE o.session_id = t.session_id) earlier
 WHERE t.id IN ($1, $2) AND r.id = t.start_request_id";

type Chunk = (&'static str, f32, &'static str);

const PLAIN: Chunk = (FIRST, 0.1, "model-a");

struct World {
    db: TestDbHandle,
    persist: PersistHandle,
}

impl World {
    async fn new() -> anyhow::Result<Option<Self>> {
        let Some(factory) = TestDb::bootstrap().await? else {
            eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
            return Ok(None);
        };
        let db = factory.acquire().await?;
        let persist = db.persist().await?;
        Ok(Some(Self { db, persist }))
    }

    async fn two_asks(&self, first: &[Chunk], second: &[Chunk]) -> anyhow::Result<(i64, i64)> {
        let pool = self.persist.pool();
        let uuid = Uuid::new_v4();
        let project = seed_project(pool, &format!("/srv/asks-{uuid}")).await?;
        let session: i64 = sqlx::query_scalar(
            "INSERT INTO sessions.sessions
                    (session_uuid, project_id, first_seen, last_seen, kind, kind_rule)
             VALUES ($1, $2, now(), now(), 'interactive', 'entrypoint_cli') RETURNING id",
        )
        .bind(uuid)
        .bind(project)
        .fetch_one(pool)
        .await?;
        seed_session_turns(pool, &uuid.to_string(), project, 3).await?;
        let turns: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM memory.operator_turns WHERE session_id = $1 ORDER BY created_at, id OFFSET 1",
        )
        .bind(session)
        .fetch_all(pool)
        .await?;
        sqlx::query(TYPED_SQL)
            .bind(&turns)
            .bind([FIRST, AGAIN].map(str::to_owned).to_vec())
            .execute(pool)
            .await?;
        let chunks: Vec<(i64, Chunk)> = turns
            .iter()
            .zip([first, second])
            .flat_map(|(turn, chunks)| chunks.iter().map(move |chunk| (*turn, *chunk)))
            .collect();
        let column = |of: fn(&Chunk) -> &'static str| -> Vec<String> {
            chunks
                .iter()
                .map(|(_, chunk)| of(chunk).to_owned())
                .collect()
        };
        sqlx::query(CHUNK_SQL)
            .bind(chunks.iter().map(|(turn, _)| *turn).collect::<Vec<i64>>())
            .bind(column(|chunk| chunk.0))
            .bind(
                chunks
                    .iter()
                    .map(|(_, chunk)| chunk.1)
                    .collect::<Vec<f32>>(),
            )
            .bind(column(|chunk| chunk.2))
            .execute(pool)
            .await?;
        Ok((turns[0], turns[1]))
    }

    async fn now_says(&self, turn: i64, words: &str) -> anyhow::Result<()> {
        sqlx::query("UPDATE memory.operator_turns SET user_prompt = $2 WHERE id = $1")
            .bind(turn)
            .bind(words)
            .execute(self.persist.pool())
            .await?;
        Ok(())
    }

    async fn second_took_the_place(
        &self,
        pair: (i64, i64),
        answered_chars: i32,
    ) -> anyhow::Result<()> {
        sqlx::query(ANSWERED_SQL)
            .bind(pair.0)
            .bind(answered_chars)
            .execute(self.persist.pool())
            .await?;
        sqlx::query(BOTH_FOLLOW_SQL)
            .bind(pair.0)
            .bind(pair.1)
            .execute(self.persist.pool())
            .await?;
        Ok(())
    }

    async fn known_of(&self, pair: (i64, i64)) -> anyhow::Result<Known> {
        let key = item_key(pair.0, pair.1);
        let standing = sqlx::query_as(STANDING_SQL)
            .bind(&key)
            .fetch_all(self.persist.pool())
            .await?;
        let resolved = sqlx::query_as(RESOLVED_SQL)
            .bind(&key)
            .fetch_all(self.persist.pool())
            .await?;
        Ok(Known { standing, resolved })
    }
}

#[derive(Debug, PartialEq)]
struct Known {
    standing: Vec<(String, String)>,
    resolved: Vec<(Option<String>, bool)>,
}

fn only(source: &str, target: &str) -> Known {
    Known {
        standing: vec![(source.to_owned(), target.to_owned())],
        resolved: vec![(Some(target.to_owned()), false)],
    }
}

#[tokio::test]
async fn equal_copies_of_a_prompt_chunk_give_a_pair_once_and_unclear_ones_give_none()
-> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let other_text = ("another text", 0.1, "model-a");
    let other_vector = (FIRST, 900.0, "model-a");
    let other_model = (FIRST, 0.1, "model-b");
    let single = world.two_asks(&[PLAIN], &[PLAIN]).await?;
    let copied = world
        .two_asks(&[PLAIN, PLAIN], &[PLAIN, PLAIN, PLAIN])
        .await?;
    let unclear = [
        world.two_asks(&[PLAIN, other_text], &[PLAIN]).await?,
        world.two_asks(&[PLAIN, other_vector], &[PLAIN]).await?,
        world.two_asks(&[PLAIN], &[PLAIN, other_model]).await?,
        world.two_asks(&[PLAIN], &[other_model]).await?,
    ];

    let seeded: Vec<(i64, i64)> = [single, copied].into_iter().chain(unclear).collect();
    let mut found: Vec<(i64, i64)> = restated_since(&world.persist, Utc::now() - Duration::days(1))
        .await?
        .iter()
        .map(|asks| (asks.turn_a, asks.turn_b))
        .filter(|pair| seeded.contains(pair))
        .collect();
    found.sort_unstable();
    assert_eq!(found, vec![single, copied]);
    world.db.cleanup().await
}

#[tokio::test]
async fn a_copied_pair_syncs_once_over_retries_and_a_changed_verdict_replaces_the_old_one()
-> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let pair = world.two_asks(&[PLAIN, PLAIN], &[PLAIN]).await?;

    sync_repeats_group_examples(&world.persist).await?;
    assert_eq!(world.known_of(pair).await?, only("ask_sent_again", "true"));
    sync_repeats_group_examples(&world.persist).await?;
    assert_eq!(world.known_of(pair).await?, only("ask_sent_again", "true"));

    world.now_says(pair.1, ADDED).await?;
    sync_repeats_group_examples(&world.persist).await?;
    assert_eq!(world.known_of(pair).await?, only("ask_added", "false"));

    world.now_says(pair.1, AGAIN).await?;
    sync_repeats_group_examples(&world.persist).await?;
    assert_eq!(world.known_of(pair).await?, only("ask_sent_again", "true"));

    world.now_says(pair.1, ANOTHER_WAY).await?;
    sync_repeats_group_examples(&world.persist).await?;
    assert_eq!(world.known_of(pair).await?.standing, []);
    world.second_took_the_place(pair, 0).await?;
    sync_repeats_group_examples(&world.persist).await?;
    assert_eq!(world.known_of(pair).await?, only("ask_replaced", "true"));
    world.second_took_the_place(pair, 40).await?;
    sync_repeats_group_examples(&world.persist).await?;
    assert_eq!(
        world.known_of(pair).await?.standing,
        [],
        "the first message got an answer after all"
    );
    world.db.cleanup().await
}
